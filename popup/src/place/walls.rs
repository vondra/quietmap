//! Per-wall candidate preparation, shared secondary-layer wall-floor helpers and inactive-layer
//! proportional ground-sample spreading for multi-receiver buildings.

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::Received;
use crate::place::Place;
use crate::place::complete_wall::complete_wall_proven_limit;
use crate::place::select::PlaceLayer;
use crate::selection::{LayerSelection, evaluation_order};
use physics::bands::{BANDS, PERIODS, lden_energy};
use physics::bound::{ReceiverBound, received_energy_bound};
use rayon::prelude::*;
use std::collections::HashMap;
use tiles::sources::Layer;

/// Layers below -30 dB of total need no per-wall re-selection during finalisation; inactive
/// layers scale proportionally to each wall's own ground energy.
pub(crate) const WALL_ACTIVE_RATIO: f64 = 0.001;
/// Per-wall secondary (-11..-30 dB) early skip/stop threshold (-24 dB of that wall's energy from
/// earlier layers): skips negligible secondary layers on loud street walls while keeping full
/// `-30 dB` evaluation on quiet courtyard walls.
pub(crate) const WALL_SECONDARY_SKIP_RATIO: f64 = 0.004;

/// One near candidate scored at a specific receiver wall.
#[derive(Clone, Copy)]
pub(crate) struct NearScored {
    pub order: f64,
    pub bound: [f64; PERIODS],
    pub near_index: usize,
    pub distance_m: f64,
}

/// Cached per-layer ray evaluations `(retained_index -> Received)` recorded during the pilot for
/// walls that may be completed in Round 1 or Round 2. `complete_wall_selections` runs the exact
/// cold stopping loop and looks up these ray results before calling `received_bands`.
pub(crate) type PilotRays = [HashMap<usize, Received>; 6];

/// Pilot selections and optional cached ray results for one wall `rx`.
pub(crate) struct PilotWallOutput {
    pub selections: Vec<LayerSelection>,
    pub rays: PilotRays,
}

/// Prepared per-layer candidate lists partitioned into near candidates (re-bounded per wall, with
/// suffix bounds for early-stopping top-`k` pilot scans) and far candidates whose top `far_head`
/// prefix is sorted descending by box-minimum `order`, plus a precomputed cumulative order table
/// over `far[far_head..]` and cached `(retained_index -> Received)` results from place selection.
pub(crate) struct PreparedRetained {
    pub near: Vec<(usize, Candidate)>,
    pub near_suffix_bound: Vec<[f64; PERIODS]>,
    pub far: Vec<(usize, Candidate)>,
    pub far_head: usize,
    pub far_tail_cumulative: Vec<f64>,
    pub far_bound: [f64; PERIODS],
    pub pair_cache: Vec<HashMap<usize, Received>>,
    pub mean_direct: [f64; PERIODS],
}

/// Returns a wall's energy from earlier layers excluding `flight_energy` when evaluating
/// `Layer::Aircraft`, because `selections[Aircraft]` already carries `flight_energy`.
pub(crate) fn other_energy_without_self(
    layer_kind: Layer,
    other_energy: [f64; PERIODS],
    flight_energy: [f64; PERIODS],
) -> [f64; PERIODS] {
    if layer_kind == Layer::Aircraft {
        std::array::from_fn(|p| (other_energy[p] - flight_energy[p]).max(0.0))
    } else {
        other_energy
    }
}

/// Accumulates one layer's wall answer into `other_energy`, subtracting `flight_energy` for
/// `Layer::Aircraft` because `other_energy` was seeded with `flight_energy`.
pub(crate) fn add_layer_energy_to_other(
    layer_kind: Layer,
    answer: [f64; PERIODS],
    flight_energy: [f64; PERIODS],
    other_energy: &mut [f64; PERIODS],
) {
    for period in 0..PERIODS {
        let added = if layer_kind == Layer::Aircraft {
            (answer[period] - flight_energy[period]).max(0.0)
        } else {
            answer[period]
        };
        other_energy[period] += added;
    }
}

/// True when one period's remaining unscreened bound is within `omitted_fraction` of `answer`,
/// or—for a secondary layer (`!primary`)—below `-24 dB` (`WALL_SECONDARY_SKIP_RATIO`) of the
/// wall's total energy `answer + other_without_self`.
pub(crate) fn period_bound_satisfied(
    remaining_bound: f64,
    answer: f64,
    other_without_self: f64,
    omitted_fraction: f64,
    primary: bool,
) -> bool {
    remaining_bound <= omitted_fraction * answer
        || (!primary
            && remaining_bound <= WALL_SECONDARY_SKIP_RATIO * (answer + other_without_self))
}

/// True when every period of a layer's remaining unscreened bound satisfies
/// [`period_bound_satisfied`]. Each period may satisfy either test independently (matching the
/// pre-loop skip when `answer == [0.0; PERIODS]`).
pub(crate) fn layer_bound_satisfied(
    remaining_bound: &[f64; PERIODS],
    answer: &[f64; PERIODS],
    other_without_self: &[f64; PERIODS],
    omitted_fraction: f64,
    primary: bool,
) -> bool {
    (0..PERIODS).all(|p| {
        period_bound_satisfied(
            remaining_bound[p],
            answer[p],
            other_without_self[p],
            omitted_fraction,
            primary,
        )
    })
}

/// Finds the top `k` near candidates at one receiver wall, stopping once remaining box-minimum
/// bounds cannot beat the `k`-th item and adding `near_suffix_bound[stopped_at]` to the remaining
/// bound. Used identically at every wall in the pilot so picked and unpicked walls execute one
/// rule.
pub(crate) fn score_top_near_candidates(
    layer_prepared: &PreparedRetained,
    receiver_position: [f64; 2],
    gain: &ReceiverBound,
    attributes: &Attributes,
    k: usize,
) -> (Vec<NearScored>, [f64; PERIODS]) {
    let mut top: Vec<NearScored> = Vec::with_capacity(k + 1);
    let mut remaining_bound = layer_prepared.far_bound;
    let mut threshold = 0.0f64;
    let mut stopped_at = layer_prepared.near.len();
    for (near_index, (_, candidate)) in layer_prepared.near.iter().enumerate() {
        if top.len() >= k && candidate.order < threshold {
            stopped_at = near_index;
            break;
        }
        let distance_m = candidate.distance_from(receiver_position);
        if distance_m > GROUND_REACH_M {
            continue;
        }
        let bound = received_energy_bound(
            &attributes[candidate.attribute].energy,
            candidate.spread(),
            distance_m,
            gain,
        );
        for (sum, val) in remaining_bound.iter_mut().zip(bound) {
            *sum += val;
        }
        let item = NearScored {
            order: lden_energy(&bound),
            bound,
            near_index,
            distance_m,
        };
        if top.len() < k || item.order > threshold {
            let pos = top.partition_point(|existing| {
                existing.order > item.order
                    || (existing.order == item.order && existing.near_index < item.near_index)
            });
            top.insert(pos, item);
            if top.len() > k {
                top.pop();
            }
            if top.len() == k {
                threshold = top[k - 1].order;
            }
        }
    }
    if stopped_at < layer_prepared.near.len() {
        for (sum, val) in remaining_bound
            .iter_mut()
            .zip(layer_prepared.near_suffix_bound[stopped_at])
        {
            *sum += val;
        }
    }
    (top, remaining_bound)
}

/// Scores and sorts all in-reach `layer_prepared.near` candidates for one completed receiver wall.
pub(crate) fn score_near_candidates(
    layer_prepared: &PreparedRetained,
    receiver_position: [f64; 2],
    gain: &ReceiverBound,
    attributes: &Attributes,
) -> (Vec<NearScored>, [f64; PERIODS]) {
    let mut near_items = Vec::with_capacity(layer_prepared.near.len());
    let mut remaining_bound = layer_prepared.far_bound;
    for (near_index, (_, candidate)) in layer_prepared.near.iter().enumerate() {
        let distance_m = candidate.distance_from(receiver_position);
        if distance_m > GROUND_REACH_M {
            continue;
        }
        let bound = received_energy_bound(
            &attributes[candidate.attribute].energy,
            candidate.spread(),
            distance_m,
            gain,
        );
        for (sum, val) in remaining_bound.iter_mut().zip(bound) {
            *sum += val;
        }
        near_items.push(NearScored {
            order: lden_energy(&bound),
            bound,
            near_index,
            distance_m,
        });
    }
    near_items.sort_unstable_by(|a, b| {
        b.order
            .total_cmp(&a.order)
            .then(a.near_index.cmp(&b.near_index))
    });
    (near_items, remaining_bound)
}

/// Moves and partitions retained candidates ONLY for `wall_active` layers (zero cloning, zero work
/// on inactive layers below `WALL_ACTIVE_RATIO`), partially ordering only the top `far_head` far
/// candidates in O(N) and precomputing cumulative order sums for the remaining far tail.
pub(crate) fn prepare_retained(
    layers: &mut [PlaceLayer],
    wall_active: &[bool; 6],
    wall_primary: &[bool; 6],
    place: &Place,
    flight_energy: &[[f64; PERIODS]],
    near_radius_m: f64,
) -> Vec<PreparedRetained> {
    layers
        .par_iter_mut()
        .enumerate()
        .map(|(layer_index, layer)| {
            let retained = std::mem::take(&mut layer.retained);
            let pair_cache = std::mem::take(&mut layer.pair_cache);
            if !wall_active[layer_index] {
                let is_aircraft = layer.layer == Layer::Aircraft;
                let mean_direct: [f64; PERIODS] = std::array::from_fn(|p| {
                    place
                        .receivers
                        .iter()
                        .enumerate()
                        .map(|(i, r)| {
                            let e = layer.receivers[i].answer_energy()[p];
                            let ground_e = if is_aircraft {
                                (e - flight_energy[i][p]).max(0.0)
                            } else {
                                e
                            };
                            r.weight * ground_e
                        })
                        .sum()
                });
                return PreparedRetained {
                    near: Vec::new(),
                    near_suffix_bound: vec![[0.0; PERIODS]],
                    far: Vec::new(),
                    far_head: 0,
                    far_tail_cumulative: Vec::new(),
                    far_bound: [0.0; PERIODS],
                    pair_cache: Vec::new(),
                    mean_direct,
                };
            }
            let mut near = Vec::new();
            let mut far = Vec::with_capacity(retained.len());
            let mut far_bound = [0.0; PERIODS];
            for (idx, candidate) in retained.into_iter().enumerate() {
                if candidate.distance_m <= near_radius_m {
                    near.push((idx, candidate));
                } else {
                    for (sum, val) in far_bound.iter_mut().zip(candidate.bound) {
                        *sum += val;
                    }
                    far.push((idx, candidate));
                }
            }
            let cmp_desc = |a: &(usize, Candidate), b: &(usize, Candidate)| {
                evaluation_order(&b.1, &a.1).then(a.0.cmp(&b.0))
            };
            near.sort_unstable_by(cmp_desc);
            let mut near_suffix_bound = vec![[0.0; PERIODS]; near.len() + 1];
            for i in (0..near.len()).rev() {
                near_suffix_bound[i] =
                    std::array::from_fn(|p| near_suffix_bound[i + 1][p] + near[i].1.bound[p]);
            }
            // Only the top `far_head` far candidates can enter the proven prefix or certainty
            // head of wall sampling; partitioning the rest in O(N) avoids an O(N log N) sort over
            // hundreds of thousands of distant sources.
            let proven = complete_wall_proven_limit(layer.layer, wall_primary[layer_index]);
            let head_limit = if wall_primary[layer_index] {
                2 * proven
            } else {
                4 * proven
            };
            let far_head = far.len().min(head_limit);
            if far_head < far.len() {
                far.select_nth_unstable_by(far_head, cmp_desc);
            }
            far[..far_head].sort_unstable_by(cmp_desc);
            let mut far_tail_cumulative = Vec::with_capacity(far.len() - far_head);
            let mut tail_acc = 0.0;
            for (_, candidate) in &far[far_head..] {
                tail_acc += candidate.order;
                far_tail_cumulative.push(tail_acc);
            }
            PreparedRetained {
                near,
                near_suffix_bound,
                far,
                far_head,
                far_tail_cumulative,
                far_bound,
                pair_cache,
                mean_direct: [0.0; PERIODS],
            }
        })
        .collect()
}

/// Copies an inactive layer's per-receiver selection plus place-mean sampled rest and spectrum
/// scaled proportionally to this wall's own ground energy (subtracting `flight_energy_rx` for
/// `Layer::Aircraft` so overhead flights never skew airport-ground allocation across walls).
pub(crate) fn copy_inactive_layer(
    source_layer: &PlaceLayer,
    mean_direct: &[f64; PERIODS],
    rx: usize,
    flight_energy_rx: [f64; PERIODS],
    dst: &mut LayerSelection,
) {
    let src = &source_layer.receivers[rx];
    dst.energy = src.energy;
    let src_energy = src.answer_energy();
    let is_aircraft = source_layer.layer == Layer::Aircraft;
    let share: [f64; PERIODS] = std::array::from_fn(|p| {
        if mean_direct[p] > 0.0 {
            let ground_e = if is_aircraft {
                (src_energy[p] - flight_energy_rx[p]).max(0.0)
            } else {
                src_energy[p]
            };
            ground_e / mean_direct[p]
        } else {
            1.0
        }
    });
    dst.estimate =
        std::array::from_fn(|p| src.estimate[p] + source_layer.mean_estimate[p] * share[p]);
    dst.spectrum = src.spectrum;
    let scaled_spectrum: [[f64; BANDS]; PERIODS] = std::array::from_fn(|p| {
        let s = share[p];
        std::array::from_fn(|b| source_layer.mean_spectrum[p][b] * s)
    });
    dst.add_spectrum(&scaled_spectrum);
    dst.contributors = src.contributors.clone();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::PlaceReceiver;
    use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
    use tiles::geo::{LocalFrame, TileId};

    #[test]
    fn secondary_stop_checks_omitted_fraction_or_wall_floor_per_period() {
        // Day and evening satisfy omitted_fraction (2 <= 0.04 * 100); night fails omitted_fraction
        // (2 > 0.04 * 1) yet satisfies the -24 dB wall floor (2 <= 0.004 * (1 + 999) = 4).
        let remaining = [2.0, 2.0, 2.0];
        let answer = [100.0, 100.0, 1.0];
        let other = [0.0, 0.0, 999.0];
        assert!(
            layer_bound_satisfied(&remaining, &answer, &other, 0.04, false),
            "secondary layer must stop when each period passes either test"
        );
        assert!(
            !layer_bound_satisfied(&remaining, &answer, &other, 0.04, true),
            "primary layer uses omitted_fraction only and must not stop on night"
        );
    }

    #[test]
    fn inactive_aircraft_ground_sample_ignores_overhead_flight_energy() {
        // Drive `prepare_retained` and `copy_inactive_layer` together: equal walls, ground [2, 6],
        // flights [200, 0], sampled ground mean 10 -> additions must be [5, 15] on both estimate
        // and spectrum (without subtracting flights, wall 0 would pull ~19.4 and wall 1 ~0.6).
        let tile = TileId { x: 2212, y: 1387 };
        let place = Place {
            frame: LocalFrame::at(tile.centre()),
            centre: tile,
            anchor: tile.centre(),
            anchor_lat: tile.centre().to_degrees().0,
            anchor_lon: tile.centre().to_degrees().1,
            weather: PlaceWeather {
                favourable: FavourableProbability {
                    by_sector: [[0.5; SECTORS]; PERIODS],
                },
                alpha_db_per_km: [0.0; BANDS],
            },
            unmodelled: Vec::new(),
            receivers: vec![
                PlaceReceiver {
                    position: [0.0, 0.0],
                    altitude_m: 4.0,
                    reflection_db: 0.0,
                    weight: 0.5,
                    facade: None,
                },
                PlaceReceiver {
                    position: [10.0, 0.0],
                    altitude_m: 4.0,
                    reflection_db: 0.0,
                    weight: 0.5,
                    facade: None,
                },
            ],
            rx_low: [0.0, 0.0],
            rx_high: [10.0, 0.0],
            building: None,
        };
        let mut layers: Vec<PlaceLayer> =
            Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
        let flights = [[200.0; PERIODS], [0.0; PERIODS]];
        let ac = &mut layers[Layer::Aircraft as usize];
        ac.receivers[0].energy = [202.0; PERIODS];
        ac.receivers[1].energy = [6.0; PERIODS];
        ac.mean_estimate = [10.0; PERIODS];
        ac.mean_spectrum = [[10.0; BANDS]; PERIODS];

        let prepared = prepare_retained(
            &mut layers,
            &[false; 6],
            &[false; 6],
            &place,
            &flights,
            100.0,
        );
        let ac_prep = &prepared[Layer::Aircraft as usize];
        assert_eq!(ac_prep.mean_direct, [4.0; PERIODS]);

        let mut w0 = LayerSelection::new(Layer::Aircraft);
        let mut w1 = LayerSelection::new(Layer::Aircraft);
        copy_inactive_layer(
            &layers[Layer::Aircraft as usize],
            &ac_prep.mean_direct,
            0,
            flights[0],
            &mut w0,
        );
        copy_inactive_layer(
            &layers[Layer::Aircraft as usize],
            &ac_prep.mean_direct,
            1,
            flights[1],
            &mut w1,
        );
        for p in 0..PERIODS {
            assert!(
                (w0.estimate[p] - 5.0).abs() < 1e-12,
                "w0.estimate={:?}",
                w0.estimate
            );
            assert!(
                (w1.estimate[p] - 15.0).abs() < 1e-12,
                "w1.estimate={:?}",
                w1.estimate
            );
            for b in 0..BANDS {
                assert!((w0.spectrum[p][b] - 5.0).abs() < 1e-12);
                assert!((w1.spectrum[p][b] - 15.0).abs() < 1e-12);
            }
        }
    }
}
