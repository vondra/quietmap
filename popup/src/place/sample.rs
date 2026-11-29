//! Unbiased PPS sampling over the remaining `(piece, receiver)` pairs and unexpanded pieces of
//! one layer after the deterministic lazy-heap prefix in `place::select`.

use crate::candidates::{Attributes, Candidate};
use crate::evaluate::{Received, Receiver, Scratch, period_sums};
use crate::place::Place;
use crate::place::queue::{LazyPairQueue, PairCand};
use crate::place::select::{
    PlaceLayer, QUIET_LAYER_RATIO, QUIET_OMITTED_FRACTION, QUIET_TOLERANCE, eval_pair,
};
use crate::selection::{MINIMUM_BATCH, PROVEN_ROUND_LIMIT, SplitMix};
use physics::bands::{PERIODS, lden_energy};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};

/// Certain pairs promoted per sampling round on audible layers (`PROVEN_ROUND_LIMIT / 4`, matching
/// initial PPS draws; quiet layers promote `2 * MINIMUM_BATCH`).
const AUDIBLE_CERTAIN_STEP: usize = PROVEN_ROUND_LIMIT / 4;
const QUIET_CERTAIN_STEP: usize = 2 * MINIMUM_BATCH;
/// Initial PPS draws per round on quiet layers (audible layers start at `AUDIBLE_CERTAIN_STEP`).
const QUIET_INITIAL_DRAWS: usize = PROVEN_ROUND_LIMIT / 8;
/// Maximum PPS draws in the last round per ring on audible vs quiet layers (487-building check:
/// holds headline Lden within 0.037 dB P95 / 0.095 dB max while bounding dense-city tail work).
const AUDIBLE_MAX_DRAWS: usize = 4 * PROVEN_ROUND_LIMIT;
const QUIET_MAX_DRAWS: usize = 2 * PROVEN_ROUND_LIMIT;

/// Checks whether this ring's Hansen-Hurwitz 2*SE satisfies `2 * SE <= tol * answer` in every
/// period. Stopping per ring avoids forcing outer rings to the draw cap when an inner ring's
/// variance already sits near tolerance, while `PlaceLayer::mean_uncertainty` sums variances
/// across rings.
fn ring_converged(variance: [f64; PERIODS], answer: [f64; PERIODS], tol: f64) -> bool {
    (0..PERIODS).all(|period| 2.0 * variance[period].sqrt() <= tol * answer[period])
}

/// Records the remaining unproved bound into `omitted_carry` for every period that stopped at the
/// draw cap without satisfying this ring's tolerance, so published uncertainty reflects the cap.
fn record_cap_uncertainty(
    omitted_carry: &mut [f64; PERIODS],
    variance: [f64; PERIODS],
    mean: [f64; PERIODS],
    answer: [f64; PERIODS],
    remaining_bound: [f64; PERIODS],
    tol: f64,
) {
    for period in 0..PERIODS {
        if 2.0 * variance[period].sqrt() > tol * answer[period] {
            omitted_carry[period] += (remaining_bound[period] - mean[period]).max(0.0);
        }
    }
}

/// Traces every uncached `(piece, rx)` pair from `pairs` in parallel and populates both the
/// ring-local `cache` and `layer.pair_cache` so pilot and complete-wall passes reuse those rays.
fn trace_missing_pairs(
    pairs: impl IntoIterator<Item = (usize, usize)>,
    layer: &mut PlaceLayer,
    retained_base: usize,
    pieces: &[Candidate],
    receivers: &[Receiver<'_, '_>],
    attributes: &Attributes,
    cache: &mut HashMap<(usize, usize), Option<(Candidate, Received)>>,
) -> Result<(), String> {
    let needed: BTreeSet<(usize, usize)> = pairs
        .into_iter()
        .filter(|pair| !cache.contains_key(pair))
        .collect();
    if needed.is_empty() {
        return Ok(());
    }
    let todo: Vec<(usize, usize)> = needed.into_iter().collect();
    let evals: Vec<Result<Option<(Candidate, Received)>, String>> = todo
        .par_iter()
        .map_init(Scratch::default, |scratch, &(piece, rx)| {
            eval_pair(&receivers[rx], &pieces[piece], attributes, scratch)
        })
        .collect();
    for ((piece, rx), result) in todo.into_iter().zip(evals) {
        layer.evaluated_pairs += 1;
        let value = result?;
        if let Some((_, received)) = &value {
            layer.pair_cache[rx].insert(retained_base + piece, *received);
        }
        cache.insert((piece, rx), value);
    }
    Ok(())
}

/// Evaluates individual certain pairs from `queue` and takes PPS draws from remaining heap pairs
/// and unexpanded pieces (one wall per unexpanded draw, zero bulk `M`-wall expansion) until this
/// ring's Hansen-Hurwitz 2*SE falls within `tol`, or the draw cap is reached.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_place_rest(
    layer: &mut PlaceLayer,
    retained_base: usize,
    queue: &mut LazyPairQueue<'_>,
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    attributes: &Attributes,
    mut quiet: bool,
    mut tol: f64,
    mut omitted_frac: f64,
    known_total_lden: f64,
    seed: u64,
) -> Result<(), String> {
    let mut unexpanded_prefix = Vec::with_capacity(queue.unexpanded_len + 1);
    unexpanded_prefix.push(0.0);
    for candidate in &queue.pieces[..queue.unexpanded_len] {
        unexpanded_prefix.push(*unexpanded_prefix.last().unwrap() + candidate.order.max(0.0));
    }
    let mut cumulative_weights = Vec::with_capacity(place.receivers.len());
    let mut weight_sum = 0.0;
    for receiver in &place.receivers {
        weight_sum += receiver.weight;
        cumulative_weights.push(weight_sum);
    }
    let pick_wall = |unit: f64| -> usize {
        cumulative_weights
            .partition_point(|&w| w <= unit * weight_sum)
            .min(place.receivers.len() - 1)
    };

    let mut cache: HashMap<(usize, usize), Option<(Candidate, Received)>> = HashMap::new();
    let mut certain_step = if quiet {
        QUIET_CERTAIN_STEP
    } else {
        AUDIBLE_CERTAIN_STEP
    };
    let mut draw_count = if quiet {
        QUIET_INITIAL_DRAWS
    } else {
        AUDIBLE_CERTAIN_STEP
    };
    let mut max_draws = if quiet {
        QUIET_MAX_DRAWS
    } else {
        AUDIBLE_MAX_DRAWS
    };
    let mut round_index = 0u64;

    loop {
        round_index += 1;
        let mut promoted: Vec<PairCand> = Vec::with_capacity(certain_step);
        for _ in 0..certain_step {
            let Some(pair) = queue.pop() else {
                break;
            };
            promoted.push(pair);
        }
        trace_missing_pairs(
            promoted.iter().map(|pair| (pair.piece, pair.rx)),
            layer,
            retained_base,
            queue.pieces,
            receivers,
            attributes,
            &mut cache,
        )?;
        for pair in promoted {
            if let Some((local, received)) =
                cache.get(&(pair.piece, pair.rx)).and_then(Option::as_ref)
            {
                layer.receivers[pair.rx].add(local, received);
            } else {
                layer.receivers[pair.rx].covered += 1;
            }
        }

        if queue.is_empty() {
            return Ok(());
        }
        let current_mean = layer.mean_energy(place);
        let remaining = queue.remaining_bound();
        if (0..PERIODS).all(|period| {
            remaining[period] + layer.omitted_carry[period] <= omitted_frac * current_mean[period]
        }) {
            for (carry, val) in layer.omitted_carry.iter_mut().zip(remaining) {
                *carry += val;
            }
            return Ok(());
        }

        let heap_slice = queue.heap.as_slice();
        let mut heap_prefix = Vec::with_capacity(heap_slice.len() + 1);
        heap_prefix.push(0.0);
        for pair in heap_slice {
            heap_prefix.push(*heap_prefix.last().unwrap() + pair.order.max(0.0));
        }
        let heap_weight = *heap_prefix.last().unwrap();
        let unexpanded_weight = unexpanded_prefix[queue.unexpanded_len];
        let total_weight = heap_weight + unexpanded_weight;
        if total_weight <= 0.0 || !total_weight.is_finite() {
            return Ok(());
        }

        let mut rng = SplitMix(seed ^ round_index.wrapping_mul(0x517c_c1b7_2722_0a95));
        let mut draws: Vec<(usize, usize, bool, f64)> = Vec::with_capacity(draw_count);
        for _ in 0..draw_count {
            let target = rng.unit() * total_weight;
            if target < heap_weight && !heap_slice.is_empty() {
                let idx = heap_prefix
                    .partition_point(|&v| v <= target)
                    .saturating_sub(1)
                    .min(heap_slice.len() - 1);
                let pair = &heap_slice[idx];
                draws.push((pair.piece, pair.rx, true, pair.order));
            } else if queue.unexpanded_len > 0 {
                let piece_target = (target - heap_weight).clamp(0.0, unexpanded_weight);
                let piece = unexpanded_prefix[..=queue.unexpanded_len]
                    .partition_point(|&v| v <= piece_target)
                    .saturating_sub(1)
                    .min(queue.unexpanded_len - 1);
                let rx = pick_wall(rng.unit());
                draws.push((piece, rx, false, queue.pieces[piece].order));
            }
        }
        trace_missing_pairs(
            draws.iter().map(|&(piece, rx, _, _)| (piece, rx)),
            layer,
            retained_base,
            queue.pieces,
            receivers,
            attributes,
            &mut cache,
        )?;

        let mut mean = [0.0; PERIODS];
        let mut square = [0.0; PERIODS];
        let draw_count_f = draws.len().max(1) as f64;
        for &(piece, rx, is_pair, item_order) in &draws {
            if item_order <= 0.0 {
                continue;
            }
            let Some((_, received)) = cache.get(&(piece, rx)).and_then(Option::as_ref) else {
                continue;
            };
            let energies = period_sums(&received.bands);
            let scale = if is_pair {
                place.receivers[rx].weight * total_weight / item_order
            } else {
                total_weight / item_order
            };
            for period in 0..PERIODS {
                let value = energies[period] * scale;
                mean[period] += value / draw_count_f;
                square[period] += value * value / draw_count_f;
            }
        }
        let variance: [f64; PERIODS] = if draws.len() <= 1 {
            [0.0; PERIODS]
        } else {
            std::array::from_fn(|period| {
                (square[period] - mean[period] * mean[period]).max(0.0) / (draw_count_f - 1.0)
            })
        };
        let answer: [f64; PERIODS] =
            std::array::from_fn(|period| current_mean[period] + mean[period]);
        if !quiet {
            let upper_bound: [f64; PERIODS] = std::array::from_fn(|period| {
                let cumulative_var = layer.mean_variance[period] + variance[period];
                answer[period] + 2.0 * cumulative_var.sqrt()
            });
            if lden_energy(&upper_bound) < QUIET_LAYER_RATIO * known_total_lden {
                quiet = true;
                tol = QUIET_TOLERANCE;
                omitted_frac = QUIET_OMITTED_FRACTION;
                certain_step = QUIET_CERTAIN_STEP;
                max_draws = QUIET_MAX_DRAWS;
            }
        }
        let converged = ring_converged(variance, answer, tol);
        if converged || draw_count >= max_draws {
            if !converged {
                record_cap_uncertainty(
                    &mut layer.omitted_carry,
                    variance,
                    mean,
                    answer,
                    remaining,
                    tol,
                );
            }
            for period in 0..PERIODS {
                layer.mean_estimate[period] += mean[period];
                layer.mean_variance[period] += variance[period];
            }
            for &(piece, rx, is_pair, item_order) in &draws {
                if item_order <= 0.0 {
                    continue;
                }
                let Some((_, received)) = cache.get(&(piece, rx)).and_then(Option::as_ref) else {
                    continue;
                };
                let weight = if is_pair {
                    place.receivers[rx].weight * total_weight / (draw_count_f * item_order)
                } else {
                    total_weight / (draw_count_f * item_order)
                };
                for (dst, src) in layer.mean_spectrum.iter_mut().zip(received.bands) {
                    for (sum, val) in dst.iter_mut().zip(src) {
                        *sum += val * weight;
                    }
                }
            }
            return Ok(());
        }
        draw_count = (draw_count * 2).min(max_draws);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::BuildingClick;
    use crate::candidates::{AttributeRef, DisplayRef, SourceAttribute};
    use crate::obstacles::{Footprint, FootprintRing, Scene};
    use crate::place::{BuildingPlace, PlaceReceiver};
    use crate::scene::Ground;
    use physics::bands::{BANDS, energy};
    use physics::bound::receiver_bound;
    use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
    use tiles::geo::{LocalFrame, TileId};
    use tiles::obstacles::EnvelopeClass;
    use tiles::sources::Layer;

    /// Drives `sample_place_rest` itself on a real multi-receiver building to the quiet draw cap
    /// without converging and asserts both that it did not take the normal bound stop and that
    /// `layer.omitted_carry` equals the exact unproved cap tail `(remaining - mean).max(0)`.
    #[test]
    fn sample_place_rest_draw_cap_records_unproved_tail_uncertainty() {
        let tile = TileId { x: 2212, y: 1387 };
        let frame = LocalFrame::at(tile.centre());
        let weather = PlaceWeather {
            favourable: FavourableProbability {
                by_sector: [[0.5; SECTORS]; PERIODS],
            },
            alpha_db_per_km: [0.0; BANDS],
        };
        let mut ground = Ground::new(frame, tile, 1, None);
        ground.insert(tile, None);
        let steps_per_m = 32_768.0 / frame.east_m_per_unit;
        let s = |m: f64| (m * steps_per_m).round() as i16;
        let barrier = tiles::obstacles::Outline {
            footprint_id: 99,
            kind: tiles::obstacles::OutlineKind::Exterior,
            envelope: tiles::obstacles::EnvelopeClass::Residential,
            height_m: 60.0,
            vertices: vec![
                [s(-60.0), s(200.0)],
                [s(-40.0), s(200.0)],
                [s(-40.0), s(-200.0)],
                [s(-60.0), s(-200.0)],
                [s(-60.0), s(200.0)],
            ],
        };
        let obs_bytes = tiles::obstacles::encode(&[barrier]);
        let obs_parsed = tiles::obstacles::Obstacles::parse(&obs_bytes).unwrap();
        let mut obstacles = Scene::new(frame);
        obstacles.insert_all(vec![(tile, Some(obs_parsed))]);
        let place = Place {
            frame,
            centre: tile,
            anchor: tile.centre(),
            anchor_lat: tile.centre().to_degrees().0,
            anchor_lon: tile.centre().to_degrees().1,
            weather,
            unmodelled: Vec::new(),
            receivers: vec![
                PlaceReceiver {
                    position: [-5.0, 0.0],
                    altitude_m: 4.0,
                    reflection_db: 0.0,
                    weight: 0.5,
                    facade: None,
                },
                PlaceReceiver {
                    position: [5.0, 0.0],
                    altitude_m: 4.0,
                    reflection_db: 0.0,
                    weight: 0.5,
                    facade: None,
                },
            ],
            rx_low: [-5.0, 0.0],
            rx_high: [5.0, 0.0],
            building: Some(BuildingPlace {
                click: BuildingClick {
                    footprint_id: 77,
                    height_m: 10.0,
                    receivers: 2,
                },
                footprint: Footprint {
                    id: 77,
                    height_m: 10.0,
                    envelope: EnvelopeClass::Residential,
                    rings: vec![FootprintRing {
                        hole: false,
                        points: vec![
                            [-5.0, -5.0],
                            [5.0, -5.0],
                            [5.0, 5.0],
                            [-5.0, 5.0],
                            [-5.0, -5.0],
                        ],
                    }],
                },
                exterior_seed: 77,
            }),
        };
        let eval_receivers: Vec<Receiver<'_, '_>> = place
            .receivers
            .iter()
            .map(|r| Receiver {
                ground: &ground,
                obstacles: &obstacles,
                position: r.position,
                altitude_m: r.altitude_m,
                weather,
                reflection_db: 0.0,
                own_footprint: 0,
            })
            .collect();

        // One loud source attribute shared across 1,000 equal-distance candidates at 100 m: 980 are
        // behind the 60 m barrier at x = -100 m (heavily diffracted) and 20 are unobstructed at
        // x = +100 m. All share the same geometric bound so PPS draws have high variance and hit
        // QUIET_MAX_DRAWS without converging against `tol = 0.001`.
        let mut attrs = Attributes::default();
        let band_e = energy(100.0) / BANDS as f64;
        let list = attrs.push(vec![SourceAttribute {
            layer: Layer::Road,
            height_m: 0.5,
            ground_percent: 0,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            home_plant: false,
            group_key: 1,
            energy: [[band_e; BANDS]; PERIODS],
            lden_power: energy(100.0),
        }]);
        let gain = receiver_bound(weather.favourable.maximum(), 0.0, weather.alpha_db_per_km);
        let pieces: Vec<Candidate> = (0..1_000usize)
            .map(|i| {
                let x = if i >= 200 && i % 40 == 0 {
                    100.0
                } else {
                    -100.0
                };
                let mut c = Candidate {
                    layer: Layer::Road,
                    line: false,
                    order: 0.0,
                    display: DisplayRef {
                        ring: 1,
                        tile: 0,
                        attribute: 0,
                    },
                    group_key: 1,
                    attribute: AttributeRef { list, index: 0 },
                    ends_m: [[x, 0.0], [x, 0.0]],
                    deck_m: None,
                    distance_m: 100.0,
                    bound: [0.0; PERIODS],
                };
                // Uniform high bound at 100 m keeps every piece in the PPS pool with identical order.
                c.bound = c.bound_at_distance(100.0, &attrs[c.attribute], &gain);
                c.order = lden_energy(&c.bound);
                c
            })
            .collect();
        let gains = [gain, gain];
        let mut queue = LazyPairQueue::new(&pieces, &gains, &place, &attrs, 0.5);
        let mut layer = PlaceLayer::new(Layer::Road, 2);
        let tol = 0.001;
        let omitted_frac = 0.0001;
        sample_place_rest(
            &mut layer,
            0,
            &mut queue,
            &place,
            &eval_receivers,
            &attrs,
            true,
            tol,
            omitted_frac,
            1.0e20,
            77,
        )
        .unwrap();
        assert!(!place.is_outdoor(), "fixture must be a real building");
        let answer = layer.mean_energy(&place);
        let remaining_after = queue.remaining_bound();
        for p in 0..PERIODS {
            assert!(
                layer.mean_estimate[p] > 0.0,
                "period {p}: draw-cap path must record a sampling estimate (not take the normal bound stop)"
            );
            assert!(
                2.0 * layer.mean_variance[p].sqrt() > tol * answer[p],
                "period {p}: fixture must stop at the draw cap without converging"
            );
            let expected_cap_carry = (remaining_after[p] - layer.mean_estimate[p]).max(0.0);
            assert!(
                expected_cap_carry > 10.0 * omitted_frac * answer[p],
                "period {p}: cap carry ({expected_cap_carry}) must exceed normal bound-stop threshold ({})",
                omitted_frac * answer[p]
            );
            assert!(
                (layer.omitted_carry[p] - expected_cap_carry).abs()
                    <= 1e-9 * expected_cap_carry.max(1.0),
                "period {p}: omitted_carry ({}) must equal exact cap tail ({expected_cap_carry})",
                layer.omitted_carry[p]
            );
        }
    }
}
