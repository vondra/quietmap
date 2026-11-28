//! Per-wall candidate preparation and local pilot ray selection for multi-receiver buildings
//! (zero cloning of quiet layers, precomputed far bounds).

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Receiver, Scratch, received_bands};
use crate::place::Place;
use crate::place::select::{LAYER_EVAL_ORDER, PlaceLayer, QUIET_OMITTED_FRACTION};
use crate::selection::{LayerSelection, OMITTED_ENERGY_FRACTION, evaluation_order};
use physics::bands::{PERIODS, lden_energy};
use physics::bound::{ReceiverBound, received_energy_bound, receiver_bound};
use rayon::prelude::*;
use tiles::sources::Layer;

/// Layers below -30 dB of total need no per-wall re-selection during finalisation (keeps quiet
/// railways/industry from smearing a steady floor onto screened walls and breaking night L90).
pub(crate) const WALL_ACTIVE_RATIO: f64 = 0.001;
/// Local pilot rays evaluated per wall on primary and secondary layers (balances large-building
/// pilot cost against stratified Nden / top-5 share accuracy).
const PILOT_RAYS_PRIMARY: usize = 40;
const PILOT_RAYS_SECONDARY: usize = 16;

/// One near candidate scored at a specific receiver wall.
#[derive(Clone, Copy)]
pub(crate) struct NearScored {
    pub order: f64,
    pub bound: [f64; PERIODS],
    pub near_index: usize,
    pub distance_m: f64,
}

/// Resumable per-layer cursor and sorted near list saved by the pilot so `complete_wall_selections`
/// continues from the pilot's rays without re-bounding, re-sorting or re-tracing them.
#[derive(Default)]
pub(crate) struct PilotLayerProgress {
    pub near_items: Vec<NearScored>,
    pub remaining_bound: [f64; PERIODS],
    pub near_cursor: usize,
    pub far_cursor: usize,
    pub taken: usize,
}

/// Pilot selections and resumable per-layer progress for one wall `rx`.
pub(crate) struct PilotWallState {
    pub selections: Vec<LayerSelection>,
    pub progress: [PilotLayerProgress; 6],
}

/// Scores and sorts `layer_prepared.near` for one receiver position, returning the sorted near
/// items and total remaining bound (`far_bound + near_bounds`).
pub(crate) fn score_near_candidates(
    layer_prepared: &PreparedRetained,
    receiver_position: [f64; 2],
    gain: &ReceiverBound,
    attributes: &Attributes,
) -> (Vec<NearScored>, [f64; PERIODS]) {
    let mut near_items = Vec::with_capacity(layer_prepared.near.len());
    let mut remaining_bound = layer_prepared.far_bound;
    for (near_index, candidate) in layer_prepared.near.iter().enumerate() {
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

/// Prepared per-layer candidate lists sorted once descending by box-minimum `order`, partitioned
/// into near candidates (re-bounded per wall) and far candidates (with precomputed bound sum).
pub(crate) struct PreparedRetained {
    pub near: Vec<Candidate>,
    pub far: Vec<Candidate>,
    pub far_bound: [f64; PERIODS],
}

/// Moves and partitions retained candidates ONLY for `wall_active` layers (zero cloning, zero work
/// on quiet layers > 18 dB below building total).
pub(crate) fn prepare_retained(
    layers: &mut [PlaceLayer],
    wall_active: &[bool; 6],
    near_radius_m: f64,
) -> Vec<PreparedRetained> {
    layers
        .iter_mut()
        .enumerate()
        .map(|(layer_index, layer)| {
            let retained = std::mem::take(&mut layer.retained);
            if !wall_active[layer_index] {
                return PreparedRetained {
                    near: Vec::new(),
                    far: Vec::new(),
                    far_bound: [0.0; PERIODS],
                };
            }
            let (mut near, mut far): (Vec<Candidate>, Vec<Candidate>) = retained
                .into_iter()
                .partition(|candidate| candidate.distance_m <= near_radius_m);
            near.par_sort_unstable_by(|a, b| evaluation_order(b, a));
            far.par_sort_unstable_by(|a, b| evaluation_order(b, a));
            let mut far_bound = [0.0; PERIODS];
            for candidate in &far {
                for (sum, val) in far_bound.iter_mut().zip(candidate.bound) {
                    *sum += val;
                }
            }
            PreparedRetained {
                near,
                far,
                far_bound,
            }
        })
        .collect()
}

/// Copies an inactive layer's per-receiver selection plus place-mean sampled rest scaled
/// proportionally to this wall's own energy so screened walls do not inherit a flat steady floor.
pub(crate) fn copy_inactive_layer(
    source_layer: &PlaceLayer,
    place: &Place,
    rx: usize,
    dst: &mut LayerSelection,
) {
    let src = &source_layer.receivers[rx];
    dst.energy = src.energy;
    dst.estimate = std::array::from_fn(|p| {
        let mean_direct: f64 = place
            .receivers
            .iter()
            .enumerate()
            .map(|(i, r)| r.weight * source_layer.receivers[i].answer_energy()[p])
            .sum();
        let share = if mean_direct > 0.0 {
            src.answer_energy()[p] / mean_direct
        } else {
            1.0
        };
        src.estimate[p] + source_layer.mean_estimate[p] * share
    });
    dst.spectrum = src.spectrum;
    dst.add_spectrum(&source_layer.mean_spectrum);
    dst.contributors = src.contributors.clone();
}

/// Evaluates the loudest local pieces per `wall_active` layer at one wall `rx` (including
/// airport-ground sources on top of `flight_energy`) and saves the sorted near list and cursors
/// so completed stratified walls resume directly without re-tracing the pilot's rays.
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
) -> Result<PilotWallState, String> {
    let gain = receiver_bound(
        place.weather.favourable.maximum(),
        place.receivers[rx].reflection_db,
        place.weather.alpha_db_per_km,
    );
    let mut selections: Vec<LayerSelection> =
        Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
    selections[Layer::Aircraft as usize].energy = flight_energy;
    let mut progress: [PilotLayerProgress; 6] = Default::default();
    let mut scratch = Scratch::default();
    for layer_kind in LAYER_EVAL_ORDER {
        let layer_index = layer_kind as usize;
        if !wall_active[layer_index] {
            copy_inactive_layer(
                &layers[layer_index],
                place,
                rx,
                &mut selections[layer_index],
            );
            continue;
        }
        let layer_prepared = &prepared[layer_index];
        if layer_prepared.near.is_empty() && layer_prepared.far.is_empty() {
            continue;
        }
        let primary = wall_primary[layer_index];
        let ray_budget = if primary {
            PILOT_RAYS_PRIMARY
        } else {
            PILOT_RAYS_SECONDARY
        };
        let omitted_fraction = if primary {
            OMITTED_ENERGY_FRACTION
        } else {
            QUIET_OMITTED_FRACTION
        };
        let (near_items, mut remaining_bound) =
            score_near_candidates(layer_prepared, receiver.position, &gain, attributes);
        let (mut near_cursor, mut far_cursor, mut taken) = (0usize, 0usize, 0usize);
        let selection = &mut selections[layer_index];
        while taken < ray_budget
            && (near_cursor < near_items.len() || far_cursor < layer_prepared.far.len())
        {
            let answer = selection.answer_energy();
            if (0..PERIODS).all(|p| remaining_bound[p] <= omitted_fraction * answer[p]) {
                break;
            }
            let take_near = match (
                near_items.get(near_cursor),
                layer_prepared.far.get(far_cursor),
            ) {
                (Some(n), Some(f)) => n.order >= f.order,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let (candidate, distance) = if take_near {
                let item = near_items[near_cursor];
                near_cursor += 1;
                for (sum, val) in remaining_bound.iter_mut().zip(item.bound) {
                    *sum = (*sum - val).max(0.0);
                }
                (&layer_prepared.near[item.near_index], item.distance_m)
            } else {
                let cand = &layer_prepared.far[far_cursor];
                far_cursor += 1;
                for (sum, val) in remaining_bound.iter_mut().zip(cand.bound) {
                    *sum = (*sum - val).max(0.0);
                }
                let dist = cand.distance_from(receiver.position);
                if dist > GROUND_REACH_M {
                    continue;
                }
                (cand, dist)
            };
            let mut local = candidate.clone();
            local.distance_m = distance;
            let received =
                received_bands(receiver, &local, &attributes[local.attribute], &mut scratch)?;
            selection.add(&local, &received);
            taken += 1;
        }
        progress[layer_index] = PilotLayerProgress {
            near_items,
            remaining_bound,
            near_cursor,
            far_cursor,
            taken,
        };
    }
    Ok(PilotWallState {
        selections,
        progress,
    })
}
