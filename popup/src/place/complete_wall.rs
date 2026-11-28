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
use crate::sampling::BoundSample;
use crate::selection::{LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION};
use physics::bands::PERIODS;
use physics::bound::receiver_bound;
use rayon::prelude::*;
use std::collections::HashMap;
use tiles::sources::Layer;

/// Proven prefix per primary layer before `BoundSample` so intermittent road/rail sources stay in
/// `Line` passes rather than steady rest (487-building check: 256 gave +5.56 % Nden bias; 768
/// keeps Nden within 0.96 % P95 / 2.74 % max).
const COMPLETE_WALL_PROVEN_AUDIBLE: usize = 768;
/// Proven prefix and draw cap on secondary (-11..-30 dB) layers on completed walls.
const COMPLETE_WALL_SECONDARY_LIMIT: usize = 128;
/// Complete-wall per-layer 2*SE tolerance (~0.15 dB, paired with `OMITTED_ENERGY_FRACTION` on
/// wall total so dominant walls converge inside 0.1 dB).
const COMPLETE_WALL_TOL_AUDIBLE: f64 = 0.035;
/// Initial `BoundSample` draw count on completed walls (converges in 1-2 rounds).
const COMPLETE_WALL_INITIAL_DRAWS: usize = 64;
/// Maximum `BoundSample` draws on a primary layer of one completed wall.
const COMPLETE_WALL_MAX_DRAWS: usize = 512;

/// Evaluates one complete wall `rx` using pre-sorted `prepared` candidates, resuming directly
/// from `resumed` pilot selections and sorted near-candidate cursors when available.
/// Only `wall_active` layers (>= -30 dB of building total) run per-wall selection; quieter layers
/// reuse Job 1's per-receiver selection plus place-mean rest estimate directly.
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
        if !wall_active[layer_index] {
            if !has_resumed {
                copy_inactive_layer(
                    &layers[layer_index],
                    place,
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
        let layer_prepared = &prepared[layer_index];
        if layer_prepared.near.is_empty() && layer_prepared.far.is_empty() {
            continue;
        }
        let primary = wall_primary[layer_index];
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
        let mut sampled = false;
        while near_cursor < near_items.len() || far_cursor < layer_prepared.far.len() {
            let answer = selection.answer_energy();
            if (0..PERIODS).all(|p| remaining_bound[p] <= omitted_fraction * answer[p]) {
                break;
            }
            if taken >= proven_limit {
                sampled = true;
                break;
            }
            let mut batch: Vec<(&Candidate, f64)> = Vec::with_capacity(MINIMUM_BATCH);
            while batch.len() < MINIMUM_BATCH
                && taken + batch.len() < proven_limit
                && (near_cursor < near_items.len() || far_cursor < layer_prepared.far.len())
            {
                let take_near = match (
                    near_items.get(near_cursor),
                    layer_prepared.far.get(far_cursor),
                ) {
                    (Some(n), Some(f)) => n.order >= f.order,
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
                    batch.push((&layer_prepared.near[item.near_index], item.distance_m));
                } else {
                    let cand = &layer_prepared.far[far_cursor];
                    far_cursor += 1;
                    for (sum, val) in remaining_bound.iter_mut().zip(cand.bound) {
                        *sum = (*sum - val).max(0.0);
                    }
                    let dist = cand.distance_from(receiver.position);
                    if dist <= GROUND_REACH_M {
                        batch.push((cand, dist));
                    }
                }
            }
            if batch.is_empty() {
                continue;
            }
            let evals: Vec<Result<(Candidate, Received), String>> = batch
                .par_iter()
                .map_init(Scratch::default, |scratch, &(candidate, dist)| {
                    let mut local = candidate.clone();
                    local.distance_m = dist;
                    let received =
                        received_bands(receiver, &local, &attributes[local.attribute], scratch)?;
                    Ok((local, received))
                })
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
                &near_items[near_cursor..],
                far_cursor,
                receiver,
                attributes,
                other_energy,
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

#[allow(clippy::too_many_arguments)]
fn sample_wall_tail(
    selection: &mut LayerSelection,
    layer_prepared: &PreparedRetained,
    remaining_near: &[NearScored],
    far_start: usize,
    receiver: &Receiver<'_, '_>,
    attributes: &Attributes,
    other_energy: [f64; PERIODS],
    tolerance: f64,
    max_draws: usize,
    seed: u64,
) -> Result<(), String> {
    let remaining_far = &layer_prepared.far[far_start..];
    let mut rest_refs: Vec<(bool, usize, f64)> =
        Vec::with_capacity(remaining_near.len() + remaining_far.len());
    let (mut near_i, mut far_i) = (0usize, 0usize);
    while near_i < remaining_near.len() && far_i < remaining_far.len() {
        if remaining_near[near_i].order >= remaining_far[far_i].order {
            rest_refs.push((true, near_i, remaining_near[near_i].order));
            near_i += 1;
        } else {
            rest_refs.push((false, far_i, remaining_far[far_i].order));
            far_i += 1;
        }
    }
    while near_i < remaining_near.len() {
        rest_refs.push((true, near_i, remaining_near[near_i].order));
        near_i += 1;
    }
    while far_i < remaining_far.len() {
        rest_refs.push((false, far_i, remaining_far[far_i].order));
        far_i += 1;
    }
    let orders: Vec<f64> = rest_refs.iter().map(|entry| entry.2).collect();
    let mut sample = BoundSample::starting_at(seed, COMPLETE_WALL_INITIAL_DRAWS);
    type SampledWallCandidate = Option<(Candidate, [f64; PERIODS], Received)>;
    let mut evaluated: HashMap<usize, SampledWallCandidate> = HashMap::new();
    loop {
        let round = sample.round(&orders);
        let mut missing: Vec<usize> = (round.certain.start..round.certain.end)
            .chain(round.draws.iter().copied())
            .filter(|idx| !evaluated.contains_key(idx))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        if !missing.is_empty() {
            let evals: Vec<Result<(usize, SampledWallCandidate), String>> = missing
                .par_iter()
                .map_init(Scratch::default, |scratch, &idx| {
                    let (is_near, sub_idx, _) = rest_refs[idx];
                    let (candidate, dist) = if is_near {
                        let item = remaining_near[sub_idx];
                        (&layer_prepared.near[item.near_index], item.distance_m)
                    } else {
                        let cand = &remaining_far[sub_idx];
                        (cand, cand.distance_from(receiver.position))
                    };
                    let item = if dist <= GROUND_REACH_M {
                        let mut local = candidate.clone();
                        local.distance_m = dist;
                        let received = received_bands(
                            receiver,
                            &local,
                            &attributes[local.attribute],
                            scratch,
                        )?;
                        let energy = period_sums(&received.bands);
                        Some((local, energy, received))
                    } else {
                        None
                    };
                    Ok((idx, item))
                })
                .collect();
            for result in evals {
                let (idx, item) = result?;
                evaluated.insert(idx, item);
            }
        }
        for idx in round.certain.start..round.certain.end {
            if let Some((local, _, received)) = evaluated.get(&idx).and_then(Option::as_ref) {
                selection.add(local, received);
            }
        }
        let (estimate, variance) = round.estimate(&orders, |idx| {
            evaluated
                .get(&idx)
                .and_then(Option::as_ref)
                .map_or([0.0; PERIODS], |(_, energy, _)| *energy)
        });
        let wall_total: [f64; PERIODS] =
            std::array::from_fn(|p| selection.answer_energy()[p] + estimate[p] + other_energy[p]);
        let layer_total: [f64; PERIODS] =
            std::array::from_fn(|p| selection.answer_energy()[p] + estimate[p]);
        if round.exhaustive
            || round.draws.len() >= max_draws
            || (0..PERIODS).all(|p| {
                let se2 = 2.0 * variance[p].sqrt();
                se2 <= tolerance * layer_total[p] || se2 <= OMITTED_ENERGY_FRACTION * wall_total[p]
            })
            || sample.converged(&round, variance, layer_total)
        {
            for period in 0..PERIODS {
                selection.estimate[period] += estimate[period];
                selection.variance[period] += variance[period];
            }
            for (idx, weight) in round.weights(&orders) {
                if let Some((local, energy, received)) =
                    evaluated.get(&idx).and_then(Option::as_ref)
                {
                    if round.exhaustive {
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
        sample.advance(&round);
    }
}
