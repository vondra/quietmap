//! Per-wall pilot ray selection for multi-receiver buildings: evaluates the same top local rays
//! with the same stopping rule on every wall regardless of whether ray evaluations are cached for
//! planned Round-1 and Round-2 completions.

use crate::candidates::{Attributes, GROUND_REACH_M};
use crate::evaluate::{Receiver, Scratch, received_bands};
use crate::place::Place;
use crate::place::select::{LAYER_EVAL_ORDER, PlaceLayer, QUIET_OMITTED_FRACTION};
use crate::place::walls::{
    PilotRays, PilotWallOutput, PreparedRetained, add_layer_energy_to_other, copy_inactive_layer,
    layer_bound_satisfied, other_energy_without_self, score_top_near_candidates,
};
use crate::selection::{LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION};
use physics::bands::PERIODS;
use physics::bound::receiver_bound;
use tiles::sources::Layer;

/// Local pilot rays evaluated per wall on primary layers (secondary layers use `MINIMUM_BATCH`).
const PILOT_RAYS_PRIMARY: usize = 40;

/// Evaluates the loudest local pieces per `wall_active` layer at one wall `rx` (including
/// airport-ground sources on top of `flight_energy`), reusing cached pairs from place selection.
/// Every wall runs the exact same early-stopping top-`k` near scan (`score_top_near_candidates`)
/// and stopping rule so picked and unpicked walls execute one estimator; `keep_rays` only records
/// traced `received_bands` results so `complete_wall_selections` reuses them without changing its
/// cold stopping rule.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pilot_wall_selections(
    layers: &[PlaceLayer],
    prepared: &[PreparedRetained],
    wall_active: &[bool; 6],
    wall_primary: &[bool; 6],
    place: &Place,
    receiver: &Receiver<'_, '_>,
    rx: usize,
    flight_energy: [f64; PERIODS],
    attributes: &Attributes,
    keep_rays: bool,
) -> Result<PilotWallOutput, String> {
    let gain = receiver_bound(
        place.weather.favourable.maximum(),
        place.receivers[rx].reflection_db,
        place.weather.alpha_db_per_km,
    );
    let mut selections: Vec<LayerSelection> =
        Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
    selections[Layer::Aircraft as usize].energy = flight_energy;
    let mut other_energy = flight_energy;
    let mut rays: PilotRays = Default::default();
    let mut scratch = Scratch::default();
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
        let total_bound: [f64; PERIODS] = std::array::from_fn(|p| {
            layer_prepared.far_bound[p] + layer_prepared.near_suffix_bound[0][p]
        });
        if !primary
            && layer_bound_satisfied(
                &total_bound,
                &[0.0; PERIODS],
                &other_without_self,
                omitted_fraction,
                false,
            )
        {
            continue;
        }
        let ray_budget = if primary {
            PILOT_RAYS_PRIMARY
        } else {
            MINIMUM_BATCH
        };
        let (near_items, mut remaining_bound) = score_top_near_candidates(
            layer_prepared,
            receiver.position,
            &gain,
            attributes,
            ray_budget,
        );
        let (mut near_cursor, mut far_cursor, mut taken) = (0usize, 0usize, 0usize);
        let selection = &mut selections[layer_index];
        let cached = layer_prepared.pair_cache.get(rx);
        let layer_rays = &mut rays[layer_index];
        while taken < ray_budget
            && (near_cursor < near_items.len() || far_cursor < layer_prepared.far_head)
        {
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
            let take_near = match (
                near_items.get(near_cursor),
                layer_prepared.far[..layer_prepared.far_head].get(far_cursor),
            ) {
                (Some(n), Some((_, f))) => n.order >= f.order,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let (retained_idx, candidate, distance) = if take_near {
                let item = near_items[near_cursor];
                near_cursor += 1;
                for (sum, val) in remaining_bound.iter_mut().zip(item.bound) {
                    *sum = (*sum - val).max(0.0);
                }
                let (idx, cand) = &layer_prepared.near[item.near_index];
                (*idx, cand, item.distance_m)
            } else {
                let (idx, cand) = &layer_prepared.far[far_cursor];
                far_cursor += 1;
                for (sum, val) in remaining_bound.iter_mut().zip(cand.bound) {
                    *sum = (*sum - val).max(0.0);
                }
                let dist = cand.distance_from(receiver.position);
                if dist > GROUND_REACH_M {
                    continue;
                }
                (*idx, cand, dist)
            };
            let mut local = candidate.clone();
            local.distance_m = distance;
            let received = match cached.and_then(|map| map.get(&retained_idx)) {
                Some(&hit) => hit,
                None => {
                    let hit = received_bands(
                        receiver,
                        &local,
                        &attributes[local.attribute],
                        &mut scratch,
                    )?;
                    if keep_rays {
                        layer_rays.insert(retained_idx, hit);
                    }
                    hit
                }
            };
            selection.add(&local, &received);
            taken += 1;
        }
        add_layer_energy_to_other(
            layer_kind,
            selection.answer_energy(),
            flight_energy,
            &mut other_energy,
        );
    }
    Ok(PilotWallOutput { selections, rays })
}

#[cfg(test)]
#[path = "wall_pilot_tests.rs"]
mod tests;
