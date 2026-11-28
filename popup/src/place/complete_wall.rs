//! Complete-wall source selection (`Resolution::CLICK` inputs) for census and stratified walls
//! using pre-sorted `PreparedRetained` candidate lists without cloning quiet layers.

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Received, Receiver, Scratch, period_sums, received_bands};
use crate::place::Place;
use crate::place::select::{LAYER_EVAL_ORDER, PlaceLayer, QUIET_OMITTED_FRACTION, QUIET_TOLERANCE};
use crate::place::walls::{
    NearScored, PilotLayerProgress, PilotWallState, PreparedRetained, copy_inactive_layer,
    score_near_candidates,
};
use crate::selection::{LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION, SplitMix};
use physics::bands::PERIODS;
use physics::bound::receiver_bound;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use tiles::sources::Layer;

/// Proven prefix per primary layer before `BoundSample` so intermittent road/rail sources stay in
/// `Line` passes rather than steady rest (487-building sweep: 256 gave +5.56 % Nden bias; 512
/// holds Nden <= 1.1 % P95 while cutting dense-city complete-wall rays by a third vs 768).
pub(crate) const COMPLETE_WALL_PROVEN_AUDIBLE: usize = 512;
/// Proven prefix and draw cap on secondary (-11..-30 dB) layers on completed walls (487-building
/// check: halving 128 -> 64 holds L90 within 0.9 dB P95 / 2.5 dB worst and the same top-5 set at
/// 90.3 %, with fewer rays on dense multi-layer buildings).
pub(crate) const COMPLETE_WALL_SECONDARY_LIMIT: usize = 64;
/// Complete-wall per-layer 2*SE tolerance (~0.15 dB, paired with `OMITTED_ENERGY_FRACTION` on
/// wall total so dominant walls converge inside 0.1 dB).
const COMPLETE_WALL_TOL_AUDIBLE: f64 = 0.035;
/// Maximum `BoundSample` draws on a primary layer of one completed wall after the 512-ray proven
/// prefix (halving 512 -> 256 bounds dense-city tail work after > 95 % of energy is proved).
const COMPLETE_WALL_MAX_DRAWS: usize = 256;

/// Evaluates one complete wall `rx` using pre-sorted `prepared` candidates, resuming directly
/// from `resumed` pilot selections and sorted near-candidate cursors when available.
/// Only `wall_active` layers (>= -30 dB of building total) run per-wall selection; quieter layers
/// reuse place selection's per-receiver selection plus proportional place-mean rest directly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn complete_wall_selections(
    layers: &[PlaceLayer],
    prepared: &[PreparedRetained],
    wall_active: &[bool; 6],
    wall_primary: &[bool; 6],
    place: &Place,
    receiver: &Receiver<'_, '_>,
    rx: usize,
    flight_energy: [f64; PERIODS],
    attributes: &Attributes,
    seed: u64,
    resumed: Option<PilotWallState>,
) -> Result<Vec<LayerSelection>, String> {
    let gain = receiver_bound(
        place.weather.favourable.maximum(),
        place.receivers[rx].reflection_db,
        place.weather.alpha_db_per_km,
    );
    let has_resumed = resumed.is_some();
    let (mut selections, mut progress) = match resumed {
        Some(state) => (state.selections, Some(state.progress)),
        None => {
            let mut empty: Vec<LayerSelection> =
                Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
            empty[Layer::Aircraft as usize].energy = flight_energy;
            (empty, None)
        }
    };
    let mut other_energy = flight_energy;

    for layer_kind in LAYER_EVAL_ORDER {
        let layer_index = layer_kind as usize;
        let layer_prepared = &prepared[layer_index];
        if !wall_active[layer_index] {
            if !has_resumed {
                copy_inactive_layer(
                    &layers[layer_index],
                    &layer_prepared.mean_direct,
                    rx,
                    &mut selections[layer_index],
                );
            }
            let answer = selections[layer_index].answer_energy();
            for period in 0..PERIODS {
                let added = if layer_kind == Layer::Aircraft {
                    (answer[period] - flight_energy[period]).max(0.0)
                } else {
                    answer[period]
                };
                other_energy[period] += added;
            }
            continue;
        }
        if layer_prepared.near.is_empty() && layer_prepared.far.is_empty() {
            continue;
        }
        let primary = wall_primary[layer_index];
        // `selections[Aircraft]` already holds `flight_energy`, so exclude it from `other_energy`
        // when stopping aircraft ground selection or sampling against wall total.
        let other_without_self: [f64; PERIODS] = if layer_kind == Layer::Aircraft {
            std::array::from_fn(|p| (other_energy[p] - flight_energy[p]).max(0.0))
        } else {
            other_energy
        };
        if !primary && !has_resumed {
            let total_bound: [f64; PERIODS] = std::array::from_fn(|p| {
                layer_prepared.far_bound[p] + layer_prepared.near_suffix_bound[0][p]
            });
            if (0..PERIODS).all(|p| total_bound[p] <= 0.004 * other_without_self[p]) {
                continue;
            }
        }
        let proven_limit = if primary {
            COMPLETE_WALL_PROVEN_AUDIBLE
        } else {
            COMPLETE_WALL_SECONDARY_LIMIT
        };
        let tolerance = if primary {
            COMPLETE_WALL_TOL_AUDIBLE
        } else {
            QUIET_TOLERANCE
        };
        let omitted_fraction = if primary {
            OMITTED_ENERGY_FRACTION
        } else {
            QUIET_OMITTED_FRACTION
        };
        let max_draws = if primary {
            COMPLETE_WALL_MAX_DRAWS
        } else {
            COMPLETE_WALL_SECONDARY_LIMIT
        };

        let PilotLayerProgress {
            near_items,
            mut remaining_bound,
            mut near_cursor,
            mut far_cursor,
            mut taken,
        } = match progress.as_mut() {
            Some(saved) => std::mem::take(&mut saved[layer_index]),
            None => {
                let (near_items, remaining_bound) =
                    score_near_candidates(layer_prepared, receiver.position, &gain, attributes);
                PilotLayerProgress {
                    near_items,
                    remaining_bound,
                    near_cursor: 0,
                    far_cursor: 0,
                    taken: 0,
                }
            }
        };

        let selection = &mut selections[layer_index];
        let cached = layer_prepared.pair_cache.get(rx);
        let far_head = layer_prepared.far_head;
        let mut sampled = false;
        while near_cursor < near_items.len() || far_cursor < layer_prepared.far.len() {
            let answer = selection.answer_energy();
            if (0..PERIODS).all(|p| {
                remaining_bound[p] <= omitted_fraction * answer[p]
                    || (!primary
                        && remaining_bound[p] <= 0.004 * (answer[p] + other_without_self[p]))
            }) {
                break;
            }
            if taken >= proven_limit
                || (far_cursor >= far_head && far_head < layer_prepared.far.len())
            {
                sampled = true;
                break;
            }
            let mut batch: Vec<(usize, &Candidate, f64)> = Vec::with_capacity(MINIMUM_BATCH);
            while batch.len() < MINIMUM_BATCH
                && taken + batch.len() < proven_limit
                && (near_cursor < near_items.len() || far_cursor < far_head)
            {
                let take_near = match (
                    near_items.get(near_cursor),
                    layer_prepared.far[..far_head].get(far_cursor),
                ) {
                    (Some(n), Some((_, f))) => n.order >= f.order,
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => break,
                };
                if take_near {
                    let item = near_items[near_cursor];
                    near_cursor += 1;
                    for (sum, val) in remaining_bound.iter_mut().zip(item.bound) {
                        *sum = (*sum - val).max(0.0);
                    }
                    let (idx, cand) = &layer_prepared.near[item.near_index];
                    batch.push((*idx, cand, item.distance_m));
                } else {
                    let (idx, cand) = &layer_prepared.far[far_cursor];
                    far_cursor += 1;
                    for (sum, val) in remaining_bound.iter_mut().zip(cand.bound) {
                        *sum = (*sum - val).max(0.0);
                    }
                    let dist = cand.distance_from(receiver.position);
                    if dist <= GROUND_REACH_M {
                        batch.push((*idx, cand, dist));
                    }
                }
            }
            if batch.is_empty() {
                continue;
            }
            let evals: Vec<Result<(Candidate, Received), String>> = batch
                .par_iter()
                .map_init(
                    Scratch::default,
                    |scratch, &(retained_idx, candidate, dist)| {
                        let mut local = candidate.clone();
                        local.distance_m = dist;
                        let received = match cached.and_then(|map| map.get(&retained_idx)) {
                            Some(&hit) => hit,
                            None => received_bands(
                                receiver,
                                &local,
                                &attributes[local.attribute],
                                scratch,
                            )?,
                        };
                        Ok((local, received))
                    },
                )
                .collect();
            for result in evals {
                let (local, received) = result?;
                selection.add(&local, &received);
                taken += 1;
            }
        }

        if sampled && (near_cursor < near_items.len() || far_cursor < layer_prepared.far.len()) {
            sample_wall_tail(
                selection,
                layer_prepared,
                cached,
                &near_items[near_cursor..],
                far_cursor,
                receiver,
                attributes,
                other_without_self,
                tolerance,
                max_draws,
                seed ^ ((rx as u64) << 16)
                    ^ (layer_index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
            )?;
        }
        let answer = selection.answer_energy();
        for period in 0..PERIODS {
            let added = if layer_kind == Layer::Aircraft {
                (answer[period] - flight_energy[period]).max(0.0)
            } else {
                answer[period]
            };
            other_energy[period] += added;
        }
    }
    Ok(selections)
}

/// Hansen-Hurwitz bound-proportional wall tail sampler that merges only the small sorted head
/// (`remaining_near` + `far[far_start..far_head]`) and binary-searches `far_tail_cumulative`
/// directly in O(log N) without copying or scanning `far[far_head..]` per wall.
#[allow(clippy::too_many_arguments)]
fn sample_wall_tail(
    selection: &mut LayerSelection,
    layer_prepared: &PreparedRetained,
    cached: Option<&HashMap<usize, Received>>,
    remaining_near: &[NearScored],
    far_start: usize,
    receiver: &Receiver<'_, '_>,
    attributes: &Attributes,
    other_energy: [f64; PERIODS],
    tolerance: f64,
    max_draws: usize,
    seed: u64,
) -> Result<(), String> {
    let far_head = layer_prepared.far_head;
    let remaining_far_head = &layer_prepared.far[far_start.min(far_head)..far_head];
    let far_tail = &layer_prepared.far[far_head..];
    let far_tail_cum = &layer_prepared.far_tail_cumulative;
    let far_tail_total = far_tail_cum.last().copied().unwrap_or(0.0);

    let mut head_refs: Vec<(bool, usize, f64)> =
        Vec::with_capacity(remaining_near.len() + remaining_far_head.len());
    let (mut near_i, mut far_i) = (0usize, 0usize);
    while near_i < remaining_near.len() && far_i < remaining_far_head.len() {
        if remaining_near[near_i].order >= remaining_far_head[far_i].1.order {
            head_refs.push((true, near_i, remaining_near[near_i].order));
            near_i += 1;
        } else {
            head_refs.push((false, far_i, remaining_far_head[far_i].1.order));
            far_i += 1;
        }
    }
    while near_i < remaining_near.len() {
        head_refs.push((true, near_i, remaining_near[near_i].order));
        near_i += 1;
    }
    while far_i < remaining_far_head.len() {
        head_refs.push((false, far_i, remaining_far_head[far_i].1.order));
        far_i += 1;
    }

    let head_len = head_refs.len();
    let tail_len = far_tail.len();
    let total_len = head_len + tail_len;
    let order_of = |idx: usize| -> f64 {
        if idx < head_len {
            head_refs[idx].2
        } else {
            far_tail[idx - head_len].1.order
        }
    };

    type SampledWallCandidate = Option<(Candidate, [f64; PERIODS], Received)>;
    let mut evaluated: HashMap<usize, SampledWallCandidate> = HashMap::new();
    let eval_one = |scratch: &mut Scratch, idx: usize| -> Result<SampledWallCandidate, String> {
        let (retained_idx, candidate, dist) = if idx < head_len {
            let (is_near, sub_idx, _) = head_refs[idx];
            if is_near {
                let item = remaining_near[sub_idx];
                let (r_idx, cand) = &layer_prepared.near[item.near_index];
                (*r_idx, cand, item.distance_m)
            } else {
                let (r_idx, cand) = &remaining_far_head[sub_idx];
                (*r_idx, cand, cand.distance_from(receiver.position))
            }
        } else {
            let (r_idx, cand) = &far_tail[idx - head_len];
            (*r_idx, cand, cand.distance_from(receiver.position))
        };
        if dist <= GROUND_REACH_M {
            let mut local = candidate.clone();
            local.distance_m = dist;
            let received = match cached.and_then(|map| map.get(&retained_idx)) {
                Some(&hit) => hit,
                None => received_bands(receiver, &local, &attributes[local.attribute], scratch)?,
            };
            let energy = period_sums(&received.bands);
            Ok(Some((local, energy, received)))
        } else {
            Ok(None)
        }
    };

    let mut first = 0usize;
    let mut size = COMPLETE_WALL_SECONDARY_LIMIT;
    loop {
        let mut head_rest: f64 = head_refs[first..].iter().map(|entry| entry.2).sum();
        let mut rest_order = head_rest + far_tail_total;
        let mut certain = first;
        while certain < head_len && head_refs[certain].2 * size as f64 >= rest_order {
            let ord = head_refs[certain].2;
            rest_order -= ord;
            head_rest -= ord;
            certain += 1;
        }
        let population = total_len - certain;
        let exhaustive = population <= size;
        let draws: Vec<usize> = if exhaustive {
            (certain..total_len).collect()
        } else {
            let head_cum: Vec<f64> = head_refs[certain..]
                .iter()
                .scan(0.0, |sum, entry| {
                    *sum += entry.2;
                    Some(*sum)
                })
                .collect();
            let head_sum = head_cum.last().copied().unwrap_or(0.0);
            let total_order = head_sum + far_tail_total;
            let mut random = SplitMix(seed ^ size as u64);
            (0..size)
                .map(|_| {
                    let target = random.unit() * total_order;
                    if target < head_sum && !head_cum.is_empty() {
                        certain
                            + head_cum
                                .partition_point(|&s| s <= target)
                                .min(head_cum.len() - 1)
                    } else if tail_len > 0 {
                        let tail_target = target - head_sum;
                        head_len
                            + far_tail_cum
                                .partition_point(|&s| s <= tail_target)
                                .min(tail_len - 1)
                    } else {
                        certain + head_cum.len().saturating_sub(1)
                    }
                })
                .collect()
        };

        let mut missing: Vec<usize> = (first..certain)
            .chain(draws.iter().copied())
            .filter(|idx| !evaluated.contains_key(idx))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        if !missing.is_empty() {
            let evals: Vec<Result<(usize, SampledWallCandidate), String>> = missing
                .par_iter()
                .map_init(Scratch::default, |scratch, &idx| {
                    Ok((idx, eval_one(scratch, idx)?))
                })
                .collect();
            for result in evals {
                let (idx, item) = result?;
                evaluated.insert(idx, item);
            }
        }
        for idx in first..certain {
            if let Some((local, _, received)) = evaluated.get(&idx).and_then(Option::as_ref) {
                selection.add(local, received);
            }
        }

        let mut estimate = [0.0; PERIODS];
        let mut square = [0.0; PERIODS];
        let count = draws.len() as f64;
        for &idx in &draws {
            let energy = evaluated
                .get(&idx)
                .and_then(Option::as_ref)
                .map_or([0.0; PERIODS], |(_, e, _)| *e);
            let probability = if exhaustive {
                1.0
            } else {
                order_of(idx) / rest_order
            };
            let scale = if exhaustive { 1.0 } else { 1.0 / count };
            for (period, value) in energy.into_iter().enumerate() {
                let weighted = value / probability;
                estimate[period] += weighted * scale;
                square[period] += weighted * weighted * scale;
            }
        }
        let variance = if exhaustive || draws.len() <= 1 {
            [0.0; PERIODS]
        } else {
            std::array::from_fn(|p| {
                (square[p] - estimate[p] * estimate[p]).max(0.0) * count / (count - 1.0) / count
            })
        };

        let wall_total: [f64; PERIODS] =
            std::array::from_fn(|p| selection.answer_energy()[p] + estimate[p] + other_energy[p]);
        let layer_total: [f64; PERIODS] =
            std::array::from_fn(|p| selection.answer_energy()[p] + estimate[p]);
        if exhaustive
            || draws.len() >= max_draws
            || (0..PERIODS).all(|p| {
                let se2 = 2.0 * variance[p].sqrt();
                se2 <= tolerance * layer_total[p] || se2 <= OMITTED_ENERGY_FRACTION * wall_total[p]
            })
        {
            for period in 0..PERIODS {
                selection.estimate[period] += estimate[period];
                selection.variance[period] += variance[period];
            }
            let mut weights: BTreeMap<usize, f64> = BTreeMap::new();
            for &idx in &draws {
                *weights.entry(idx).or_default() += 1.0;
            }
            for (idx, hits) in weights {
                let weight = if exhaustive {
                    1.0
                } else {
                    hits / (count * order_of(idx) / rest_order)
                };
                if let Some((local, energy, received)) =
                    evaluated.get(&idx).and_then(Option::as_ref)
                {
                    if exhaustive {
                        selection.add(local, received);
                        for (est, val) in selection.estimate.iter_mut().zip(energy) {
                            *est -= val;
                        }
                    } else {
                        selection.evaluated += 1;
                        selection.add_spectrum(&received.bands.map(|per| per.map(|v| v * weight)));
                    }
                }
            }
            return Ok(());
        }
        first = certain;
        size *= 2;
    }
}
