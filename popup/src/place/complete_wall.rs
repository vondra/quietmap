//! Complete-wall source selection (`Resolution::CLICK` inputs) for census and stratified walls
//! using pre-sorted `PreparedRetained` candidate lists without cloning quiet layers.

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Received, Receiver, Scratch, received_bands};
use crate::place::Place;
use crate::place::select::{LAYER_EVAL_ORDER, PlaceLayer, QUIET_OMITTED_FRACTION, QUIET_TOLERANCE};
use crate::place::wall_tail::sample_wall_tail;
use crate::place::walls::{
    PilotRays, PreparedRetained, add_layer_energy_to_other, copy_inactive_layer,
    layer_bound_satisfied, other_energy_without_self, score_near_candidates,
};
use crate::selection::{LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION};
use physics::bands::PERIODS;
use physics::bound::receiver_bound;
use rayon::prelude::*;
use tiles::sources::Layer;

/// Proven prefixes before Hansen-Hurwitz wall-tail sampling on completed walls.
/// Split by whether a layer is pass-based (`Road`, `Railway`) vs non-pass-based (`Building`,
/// `Industrial`, `Ship`, `Aircraft`, which include airport movements and duty-cycle sources):
/// pass-based layers keep `768/128` so sparse passes stay in `Line` distributions rather than
/// steady tail estimates (487-building ablation: 768/128 cuts night L90 > 1 dB from 32 to 19–21
/// against 512/64, while 1,024/128 reaches 19).
pub(crate) const COMPLETE_WALL_PROVEN_PASS: usize = 768;
pub(crate) const COMPLETE_WALL_PROVEN_NON_PASS: usize = 512;
pub(crate) const COMPLETE_WALL_SECONDARY_PASS: usize = 128;
pub(crate) const COMPLETE_WALL_SECONDARY_NON_PASS: usize = 64;
/// Initial Hansen-Hurwitz draw count in `wall_tail::sample_wall_tail` (independent of secondary
/// proven prefix so raising secondary proven does not inflate primary tail draws).
pub(crate) const COMPLETE_WALL_INITIAL_DRAWS: usize = 64;
/// Maximum Hansen-Hurwitz draws on a secondary layer of one completed wall.
const COMPLETE_WALL_SECONDARY_MAX_DRAWS: usize = 64;
/// Complete-wall per-layer 2*SE tolerance (~0.15 dB, paired with `OMITTED_ENERGY_FRACTION` on
/// wall total so dominant walls converge inside 0.1 dB).
const COMPLETE_WALL_TOL_AUDIBLE: f64 = 0.035;
/// Maximum Hansen-Hurwitz draws on a primary layer of one completed wall after the proven prefix.
const COMPLETE_WALL_MAX_DRAWS: usize = 256;

/// Proven prefix limit for one layer on a completed wall: pass-based layers (`Road`, `Railway`)
/// keep a longer prefix so sparse night passes stay in `Line` distributions rather than steady
/// tail estimates.
pub(crate) fn complete_wall_proven_limit(layer: Layer, primary: bool) -> usize {
    let pass_based = matches!(layer, Layer::Road | Layer::Railway);
    match (primary, pass_based) {
        (true, true) => COMPLETE_WALL_PROVEN_PASS,
        (true, false) => COMPLETE_WALL_PROVEN_NON_PASS,
        (false, true) => COMPLETE_WALL_SECONDARY_PASS,
        (false, false) => COMPLETE_WALL_SECONDARY_NON_PASS,
    }
}

/// Evaluates one complete wall `rx` using pre-sorted `prepared` candidates, always executing the
/// same cold batch stopping loop while reusing any cached `pilot_rays` from the pilot before
/// calling `received_bands`. Only `wall_active` layers (>= -30 dB of building total) run per-wall
/// selection; quieter layers reuse place selection's per-receiver selection plus proportional
/// ground-only rest directly.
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
    pilot_rays: Option<&PilotRays>,
    parallel_rays: bool,
) -> Result<Vec<LayerSelection>, String> {
    let gain = receiver_bound(
        place.weather.favourable.maximum(),
        place.receivers[rx].reflection_db,
        place.weather.alpha_db_per_km,
    );
    let mut selections: Vec<LayerSelection> =
        Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
    selections[Layer::Aircraft as usize].energy = flight_energy;
    let mut other_energy = flight_energy;
    let mut wall_scratch = Scratch::default();

    for layer_kind in LAYER_EVAL_ORDER {
        let layer_index = layer_kind as usize;
        let layer_prepared = &prepared[layer_index];
        if !wall_active[layer_index] {
            copy_inactive_layer(
                &layers[layer_index],
                &layer_prepared.mean_direct,
                rx,
                flight_energy,
                &mut selections[layer_index],
            );
            add_layer_energy_to_other(
                layer_kind,
                selections[layer_index].answer_energy(),
                flight_energy,
                &mut other_energy,
            );
            continue;
        }
        if layer_prepared.near.is_empty() && layer_prepared.far.is_empty() {
            continue;
        }
        let primary = wall_primary[layer_index];
        let other_without_self = other_energy_without_self(layer_kind, other_energy, flight_energy);
        let omitted_fraction = if primary {
            OMITTED_ENERGY_FRACTION
        } else {
            QUIET_OMITTED_FRACTION
        };
        if !primary {
            let total_bound: [f64; PERIODS] = std::array::from_fn(|p| {
                layer_prepared.far_bound[p] + layer_prepared.near_suffix_bound[0][p]
            });
            if layer_bound_satisfied(
                &total_bound,
                &[0.0; PERIODS],
                &other_without_self,
                omitted_fraction,
                false,
            ) {
                continue;
            }
        }
        let proven_limit = complete_wall_proven_limit(layer_kind, primary);
        let tolerance = if primary {
            COMPLETE_WALL_TOL_AUDIBLE
        } else {
            QUIET_TOLERANCE
        };
        let max_draws = if primary {
            COMPLETE_WALL_MAX_DRAWS
        } else {
            COMPLETE_WALL_SECONDARY_MAX_DRAWS
        };

        let (near_items, mut remaining_bound) =
            score_near_candidates(layer_prepared, receiver.position, &gain, attributes);
        let mut near_cursor = 0usize;
        let mut far_cursor = 0usize;
        let mut taken = 0usize;

        let selection = &mut selections[layer_index];
        let cached = layer_prepared.pair_cache.get(rx);
        let layer_pilot_rays = pilot_rays.map(|r| &r[layer_index]);
        let far_head = layer_prepared.far_head;
        let mut sampled = false;
        while near_cursor < near_items.len() || far_cursor < layer_prepared.far.len() {
            let answer = selection.answer_energy();
            if layer_bound_satisfied(
                &remaining_bound,
                &answer,
                &other_without_self,
                omitted_fraction,
                primary,
            ) {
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
            let eval_item = |scratch: &mut Scratch,
                             &(retained_idx, candidate, dist): &(usize, &Candidate, f64)|
             -> Result<(Candidate, Received), String> {
                let mut local = candidate.clone();
                local.distance_m = dist;
                let received = match cached
                    .and_then(|map| map.get(&retained_idx))
                    .or_else(|| layer_pilot_rays.and_then(|map| map.get(&retained_idx)))
                {
                    Some(&hit) => hit,
                    None => {
                        received_bands(receiver, &local, &attributes[local.attribute], scratch)?
                    }
                };
                Ok((local, received))
            };
            if parallel_rays {
                let evals: Vec<Result<(Candidate, Received), String>> = batch
                    .par_iter()
                    .map_init(Scratch::default, eval_item)
                    .collect();
                for result in evals {
                    let (local, received) = result?;
                    selection.add(&local, &received);
                    taken += 1;
                }
            } else {
                for item in &batch {
                    let (local, received) = eval_item(&mut wall_scratch, item)?;
                    selection.add(&local, &received);
                    taken += 1;
                }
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
                parallel_rays,
                &mut wall_scratch,
            )?;
        }
        add_layer_energy_to_other(
            layer_kind,
            selection.answer_energy(),
            flight_energy,
            &mut other_energy,
        );
    }
    Ok(selections)
}

#[cfg(test)]
#[path = "complete_wall_tests.rs"]
mod tests;
