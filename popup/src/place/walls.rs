//! Per-wall candidate preparation and local pilot ray selection for multi-receiver buildings
//! (zero cloning of quiet layers, precomputed far bounds).

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Received, Receiver, Scratch, received_bands};
use crate::place::Place;
use crate::place::select::{LAYER_EVAL_ORDER, PlaceLayer, QUIET_OMITTED_FRACTION};
use crate::selection::{LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION, evaluation_order};
use physics::bands::{BANDS, PERIODS, lden_energy};
use physics::bound::{ReceiverBound, received_energy_bound, receiver_bound};
use rayon::prelude::*;
use std::collections::HashMap;
use tiles::sources::Layer;

/// Layers below -30 dB of total need no per-wall re-selection during finalisation (487-building
/// sweep: -18 dB gave 4.4 dB worst night L90 and 88.5 % top-5 match, -24 dB gave 89.3 %, -30 dB
/// holds L90 within 0.8 / 2.3 dB and top-5 at 90.6 %); inactive layers scale proportionally.
pub(crate) const WALL_ACTIVE_RATIO: f64 = 0.001;
/// Local pilot rays evaluated per wall on primary layers (487-building sweep: raising primary
/// pilot rays from 16 to 40 halved pilot-to-complete Nden difference; secondary layers use
/// `MINIMUM_BATCH`).
const PILOT_RAYS_PRIMARY: usize = 40;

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

/// Finds only the top `k` near candidates at `receiver_position` without scoring or sorting the
/// tail whose building-wide box bound `candidate.order` already falls below the `k`-th wall bound
/// (exact same top-`k` order as `score_near_candidates` because `near` is sorted descending by
/// `candidate.order >= bound_at_wall`). Used on pilot-only walls (`keep_progress == false`).
fn score_top_near_candidates(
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

/// Prepared per-layer candidate lists sorted once descending by box-minimum `order`, partitioned
/// into near candidates (re-bounded per wall) and far candidates (with precomputed bound sum),
/// together with cached `(retained_index -> Received)` results from place selection.
pub(crate) struct PreparedRetained {
    pub near: Vec<(usize, Candidate)>,
    pub near_suffix_bound: Vec<[f64; PERIODS]>,
    pub far: Vec<(usize, Candidate)>,
    pub far_bound: [f64; PERIODS],
    pub pair_cache: Vec<HashMap<usize, Received>>,
    pub mean_direct: [f64; PERIODS],
}

/// Moves and partitions retained candidates ONLY for `wall_active` layers (zero cloning, zero work
/// on inactive layers below `WALL_ACTIVE_RATIO`), precomputing length-weighted direct means once
/// per inactive layer.
pub(crate) fn prepare_retained(
    layers: &mut [PlaceLayer],
    wall_active: &[bool; 6],
    place: &Place,
    near_radius_m: f64,
) -> Vec<PreparedRetained> {
    layers
        .iter_mut()
        .enumerate()
        .map(|(layer_index, layer)| {
            let retained = std::mem::take(&mut layer.retained);
            let pair_cache = std::mem::take(&mut layer.pair_cache);
            if !wall_active[layer_index] {
                let mean_direct: [f64; PERIODS] = std::array::from_fn(|p| {
                    place
                        .receivers
                        .iter()
                        .enumerate()
                        .map(|(i, r)| r.weight * layer.receivers[i].answer_energy()[p])
                        .sum()
                });
                return PreparedRetained {
                    near: Vec::new(),
                    near_suffix_bound: Vec::new(),
                    far: Vec::new(),
                    far_bound: [0.0; PERIODS],
                    pair_cache: Vec::new(),
                    mean_direct,
                };
            }
            let (mut near, mut far): (Vec<_>, Vec<_>) = retained
                .into_iter()
                .enumerate()
                .partition(|(_, candidate)| candidate.distance_m <= near_radius_m);
            near.par_sort_unstable_by(|a, b| evaluation_order(&b.1, &a.1));
            far.par_sort_unstable_by(|a, b| evaluation_order(&b.1, &a.1));
            let mut near_suffix_bound = vec![[0.0; PERIODS]; near.len() + 1];
            for i in (0..near.len()).rev() {
                let next = near_suffix_bound[i + 1];
                near_suffix_bound[i] = std::array::from_fn(|p| next[p] + near[i].1.bound[p]);
            }
            let mut far_bound = [0.0; PERIODS];
            for (_, candidate) in &far {
                for (sum, val) in far_bound.iter_mut().zip(candidate.bound) {
                    *sum += val;
                }
            }
            PreparedRetained {
                near,
                near_suffix_bound,
                far,
                far_bound,
                pair_cache,
                mean_direct: [0.0; PERIODS],
            }
        })
        .collect()
}

/// Copies an inactive layer's per-receiver selection plus place-mean sampled rest and spectrum
/// scaled proportionally to this wall's own energy so screened walls do not inherit a flat floor.
pub(crate) fn copy_inactive_layer(
    source_layer: &PlaceLayer,
    mean_direct: &[f64; PERIODS],
    rx: usize,
    dst: &mut LayerSelection,
) {
    let src = &source_layer.receivers[rx];
    dst.energy = src.energy;
    let src_energy = src.answer_energy();
    let share: [f64; PERIODS] = std::array::from_fn(|p| {
        if mean_direct[p] > 0.0 {
            src_energy[p] / mean_direct[p]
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

/// Evaluates the loudest local pieces per `wall_active` layer at one wall `rx` (including
/// airport-ground sources on top of `flight_energy`), reusing cached pairs from place selection,
/// and saves the sorted near list and cursors only when `keep_progress` is true (Round-2 walls).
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
    keep_progress: bool,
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
        let layer_prepared = &prepared[layer_index];
        if !wall_active[layer_index] {
            copy_inactive_layer(
                &layers[layer_index],
                &layer_prepared.mean_direct,
                rx,
                &mut selections[layer_index],
            );
            continue;
        }
        if layer_prepared.near.is_empty() && layer_prepared.far.is_empty() {
            continue;
        }
        let primary = wall_primary[layer_index];
        let ray_budget = if primary {
            PILOT_RAYS_PRIMARY
        } else {
            MINIMUM_BATCH
        };
        let omitted_fraction = if primary {
            OMITTED_ENERGY_FRACTION
        } else {
            QUIET_OMITTED_FRACTION
        };
        let (near_items, mut remaining_bound) = if keep_progress {
            score_near_candidates(layer_prepared, receiver.position, &gain, attributes)
        } else {
            score_top_near_candidates(
                layer_prepared,
                receiver.position,
                &gain,
                attributes,
                ray_budget,
            )
        };
        let (mut near_cursor, mut far_cursor, mut taken) = (0usize, 0usize, 0usize);
        let selection = &mut selections[layer_index];
        let cached = layer_prepared.pair_cache.get(rx);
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
                    received_bands(receiver, &local, &attributes[local.attribute], &mut scratch)?
                }
            };
            selection.add(&local, &received);
            taken += 1;
        }
        if keep_progress {
            progress[layer_index] = PilotLayerProgress {
                near_items,
                remaining_bound,
                near_cursor,
                far_cursor,
                taken,
            };
        }
    }
    Ok(PilotWallState {
        selections,
        progress,
    })
}
