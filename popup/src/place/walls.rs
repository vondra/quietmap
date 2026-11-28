//! Per-wall candidate preparation, local pilot selection and complete-wall selection for
//! multi-receiver building finalisation (zero cloning of quiet layers, precomputed far bounds).

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Received, Receiver, Scratch, period_sums, received_bands};
use crate::place::Place;
use crate::place::select::{LAYER_EVAL_ORDER, PlaceLayer, candidate_spread};
use crate::sampling::BoundSample;
use crate::selection::{LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION, evaluation_order};
use physics::bands::{PERIODS, lden_energy};
use physics::bound::{received_energy_bound, receiver_bound};
use rayon::prelude::*;
use std::collections::HashMap;
use tiles::sources::Layer;

/// Layers below -18 dB of total need no per-wall re-selection during finalisation.
pub(crate) const WALL_ACTIVE_RATIO: f64 = 0.015;
const QUIET_TOLERANCE: f64 = 0.045;
const QUIET_OMITTED_FRACTION: f64 = 0.04;
/// Proven prefix per primary layer before `BoundSample` so intermittent road/rail sources stay in
/// `Line` passes rather than steady rest.
const COMPLETE_WALL_PROVEN_AUDIBLE: usize = 768;
const COMPLETE_WALL_PROVEN_SECONDARY: usize = 128;
const COMPLETE_WALL_TOL_AUDIBLE: f64 = 0.035;
const COMPLETE_WALL_MAX_DRAWS: usize = 512;
const COMPLETE_WALL_SECONDARY_DRAWS: usize = 128;
const PILOT_RAYS_PRIMARY: usize = 40;
const PILOT_RAYS_SECONDARY: usize = 16;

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
        .map(|(li, l)| {
            let retained = std::mem::take(&mut l.retained);
            if !wall_active[li] {
                return PreparedRetained {
                    near: Vec::new(),
                    far: Vec::new(),
                    far_bound: [0.0; PERIODS],
                };
            }
            let (mut near, mut far): (Vec<Candidate>, Vec<Candidate>) = retained
                .into_iter()
                .partition(|c| c.distance_m <= near_radius_m);
            near.par_sort_unstable_by(|a, b| evaluation_order(b, a));
            far.par_sort_unstable_by(|a, b| evaluation_order(b, a));
            let mut far_bound = [0.0; PERIODS];
            for c in &far {
                for (s, v) in far_bound.iter_mut().zip(c.bound) {
                    *s += v;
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

/// Evaluates the loudest local pieces per `wall_active` layer at one wall `rx` to give every wall
/// (front and courtyard alike) an accurate local energy & share pilot.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pilot_wall_selections(
    layers: &[PlaceLayer],
    prepared: &[PreparedRetained],
    wall_active: &[bool; 6],
    wall_primary: &[bool; 6],
    place: &Place,
    receiver: &Receiver<'_, '_>,
    rx: usize,
    attributes: &Attributes,
) -> Result<Vec<LayerSelection>, String> {
    let gain = receiver_bound(
        place.weather.favourable.maximum(),
        place.receivers[rx].reflection_db,
        place.weather.alpha_db_per_km,
    );
    let mut sels: Vec<LayerSelection> =
        Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
    let mut scratch = Scratch::default();
    for layer_kind in LAYER_EVAL_ORDER {
        let li = layer_kind as usize;
        if layer_kind == Layer::Aircraft {
            continue;
        }
        if !wall_active[li] {
            let src = &layers[li].receivers[rx];
            let dst = &mut sels[li];
            dst.energy = src.energy;
            dst.estimate = std::array::from_fn(|p| src.estimate[p] + layers[li].mean_estimate[p]);
            dst.spectrum = src.spectrum;
            dst.add_spectrum(&layers[li].mean_spectrum);
            dst.contributors = src.contributors.clone();
            continue;
        }
        let prep = &prepared[li];
        if prep.near.is_empty() && prep.far.is_empty() {
            continue;
        }
        let ray_budget = if wall_primary[li] {
            PILOT_RAYS_PRIMARY
        } else {
            PILOT_RAYS_SECONDARY
        };
        let mut near_scored: Vec<(f64, usize, f64)> = Vec::with_capacity(prep.near.len());
        for (idx, c) in prep.near.iter().enumerate() {
            let d = c.distance_from(receiver.position);
            if d <= GROUND_REACH_M {
                let bound = received_energy_bound(
                    &attributes[c.attribute].energy,
                    candidate_spread(c),
                    d,
                    &gain,
                );
                near_scored.push((lden_energy(&bound), idx, d));
            }
        }
        near_scored.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let (mut ni, mut fi, mut done) = (0usize, 0usize, 0usize);
        let sel = &mut sels[li];
        while done < ray_budget && (ni < near_scored.len() || fi < prep.far.len()) {
            let take_near = match (near_scored.get(ni), prep.far.get(fi)) {
                (Some(n), Some(f)) => n.0 >= f.order,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let (cand, dist) = if take_near {
                let (_, idx, d) = near_scored[ni];
                ni += 1;
                (&prep.near[idx], d)
            } else {
                let c = &prep.far[fi];
                fi += 1;
                let d = c.distance_from(receiver.position);
                if d > GROUND_REACH_M {
                    continue;
                }
                (c, d)
            };
            let mut local = cand.clone();
            local.distance_m = dist;
            let r = received_bands(receiver, &local, &attributes[local.attribute], &mut scratch)?;
            sel.add(&local, &r);
            done += 1;
        }
    }
    Ok(sels)
}

/// Evaluates one complete wall `rx` using pre-sorted `prepared` candidates (zero cloning/re-sorting).
/// Only `wall_active` layers (>= -18 dB of building total) run per-wall selection; quieter layers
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
) -> Result<Vec<LayerSelection>, String> {
    let gain = receiver_bound(
        place.weather.favourable.maximum(),
        place.receivers[rx].reflection_db,
        place.weather.alpha_db_per_km,
    );
    let mut sels: Vec<LayerSelection> =
        Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
    sels[Layer::Aircraft as usize].energy = flight_energy;
    let mut other_energy = flight_energy;

    for layer_kind in LAYER_EVAL_ORDER {
        let li = layer_kind as usize;
        if !wall_active[li] {
            if layer_kind != Layer::Aircraft {
                let src = &layers[li].receivers[rx];
                let dst = &mut sels[li];
                dst.energy = src.energy;
                dst.estimate =
                    std::array::from_fn(|p| src.estimate[p] + layers[li].mean_estimate[p]);
                dst.spectrum = src.spectrum;
                dst.add_spectrum(&layers[li].mean_spectrum);
                dst.contributors = src.contributors.clone();
                let ans = dst.answer_energy();
                for (tot, val) in other_energy.iter_mut().zip(ans) {
                    *tot += val;
                }
            }
            continue;
        }
        let prep = &prepared[li];
        if prep.near.is_empty() && prep.far.is_empty() {
            continue;
        }
        let primary = wall_primary[li];
        let proven_limit = if primary {
            COMPLETE_WALL_PROVEN_AUDIBLE
        } else {
            COMPLETE_WALL_PROVEN_SECONDARY
        };
        let tol = if primary {
            COMPLETE_WALL_TOL_AUDIBLE
        } else {
            QUIET_TOLERANCE
        };
        let omitted_frac = if primary {
            OMITTED_ENERGY_FRACTION
        } else {
            QUIET_OMITTED_FRACTION
        };
        let max_draws = if primary {
            COMPLETE_WALL_MAX_DRAWS
        } else {
            COMPLETE_WALL_SECONDARY_DRAWS
        };

        let mut near_items: Vec<(f64, [f64; PERIODS], usize, f64)> =
            Vec::with_capacity(prep.near.len());
        let mut rem_bound = prep.far_bound;
        for (idx, c) in prep.near.iter().enumerate() {
            let d = c.distance_from(receiver.position);
            if d > GROUND_REACH_M {
                continue;
            }
            let b = received_energy_bound(
                &attributes[c.attribute].energy,
                candidate_spread(c),
                d,
                &gain,
            );
            for (s, v) in rem_bound.iter_mut().zip(b) {
                *s += v;
            }
            near_items.push((lden_energy(&b), b, idx, d));
        }
        near_items.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));

        let sel = &mut sels[li];
        let (mut ni, mut fi, mut taken) = (0usize, 0usize, 0usize);
        let mut sampled = false;
        while ni < near_items.len() || fi < prep.far.len() {
            let ans = sel.answer_energy();
            if (0..PERIODS).all(|p| rem_bound[p] <= omitted_frac * ans[p]) {
                break;
            }
            if taken >= proven_limit {
                sampled = true;
                break;
            }
            let mut batch: Vec<(&Candidate, f64)> = Vec::with_capacity(MINIMUM_BATCH);
            while batch.len() < MINIMUM_BATCH
                && taken + batch.len() < proven_limit
                && (ni < near_items.len() || fi < prep.far.len())
            {
                let take_near = match (near_items.get(ni), prep.far.get(fi)) {
                    (Some(n), Some(f)) => n.0 >= f.order,
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => break,
                };
                if take_near {
                    let (_, b, idx, d) = near_items[ni];
                    ni += 1;
                    for (s, v) in rem_bound.iter_mut().zip(b) {
                        *s = (*s - v).max(0.0);
                    }
                    batch.push((&prep.near[idx], d));
                } else {
                    let c = &prep.far[fi];
                    fi += 1;
                    for (s, v) in rem_bound.iter_mut().zip(c.bound) {
                        *s = (*s - v).max(0.0);
                    }
                    let d = c.distance_from(receiver.position);
                    if d <= GROUND_REACH_M {
                        batch.push((c, d));
                    }
                }
            }
            if batch.is_empty() {
                continue;
            }
            let evals: Vec<Result<(Candidate, Received), String>> = batch
                .par_iter()
                .map_init(Scratch::default, |sc, &(cand, dist)| {
                    let mut local = cand.clone();
                    local.distance_m = dist;
                    let r = received_bands(receiver, &local, &attributes[local.attribute], sc)?;
                    Ok((local, r))
                })
                .collect();
            for res in evals {
                let (local, r) = res?;
                sel.add(&local, &r);
                taken += 1;
            }
        }

        if sampled && (ni < near_items.len() || fi < prep.far.len()) {
            let rem_len = (near_items.len() - ni) + (prep.far.len() - fi);
            let mut rest_ref: Vec<(bool, usize, f64)> = Vec::with_capacity(rem_len);
            let (mut a, mut b) = (ni, fi);
            while a < near_items.len() && b < prep.far.len() {
                if near_items[a].0 >= prep.far[b].order {
                    rest_ref.push((true, a, near_items[a].0));
                    a += 1;
                } else {
                    rest_ref.push((false, b, prep.far[b].order));
                    b += 1;
                }
            }
            while a < near_items.len() {
                rest_ref.push((true, a, near_items[a].0));
                a += 1;
            }
            while b < prep.far.len() {
                rest_ref.push((false, b, prep.far[b].order));
                b += 1;
            }
            let orders: Vec<f64> = rest_ref.iter().map(|x| x.2).collect();
            let mut sample = BoundSample::starting_at(
                seed ^ ((rx as u64) << 16) ^ (li as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
                64,
            );
            let mut eval_map: HashMap<usize, Option<(Candidate, [f64; PERIODS], Received)>> =
                HashMap::new();
            loop {
                let round = sample.round(&orders);
                let mut missing: Vec<usize> = (round.certain.start..round.certain.end)
                    .chain(round.draws.iter().copied())
                    .filter(|idx| !eval_map.contains_key(idx))
                    .collect();
                missing.sort_unstable();
                missing.dedup();
                type SampledWallCand = Option<(Candidate, [f64; PERIODS], Received)>;
                if !missing.is_empty() {
                    let evals: Vec<Result<(usize, SampledWallCand), String>> = missing
                        .par_iter()
                        .map_init(Scratch::default, |sc, &idx| {
                            let (is_near, sub_idx, _) = rest_ref[idx];
                            let (cand, dist) = if is_near {
                                let (_, _, ci, d) = near_items[sub_idx];
                                (&prep.near[ci], d)
                            } else {
                                let c = &prep.far[sub_idx];
                                (c, c.distance_from(receiver.position))
                            };
                            let evaluated = if dist <= GROUND_REACH_M {
                                let mut local = cand.clone();
                                local.distance_m = dist;
                                let r = received_bands(
                                    receiver,
                                    &local,
                                    &attributes[local.attribute],
                                    sc,
                                )?;
                                let e = period_sums(&r.bands);
                                Some((local, e, r))
                            } else {
                                None
                            };
                            Ok((idx, evaluated))
                        })
                        .collect();
                    for res in evals {
                        let (idx, evaluated) = res?;
                        eval_map.insert(idx, evaluated);
                    }
                }
                for idx in round.certain.start..round.certain.end {
                    if let Some((local, _, r)) = eval_map.get(&idx).and_then(Option::as_ref) {
                        sel.add(local, r);
                    }
                }
                let (est, var) = round.estimate(&orders, |idx| {
                    eval_map
                        .get(&idx)
                        .and_then(Option::as_ref)
                        .map_or([0.0; PERIODS], |(_, e, _)| *e)
                });
                let wall_total: [f64; PERIODS] =
                    std::array::from_fn(|p| sel.answer_energy()[p] + est[p] + other_energy[p]);
                let total_ans: [f64; PERIODS] =
                    std::array::from_fn(|p| sel.answer_energy()[p] + est[p]);
                if round.exhaustive
                    || round.draws.len() >= max_draws
                    || (0..PERIODS).all(|p| {
                        let se2 = 2.0 * var[p].sqrt();
                        se2 <= tol * total_ans[p] || se2 <= 0.025 * wall_total[p]
                    })
                    || sample.converged(&round, var, total_ans)
                {
                    for p in 0..PERIODS {
                        sel.estimate[p] += est[p];
                        sel.variance[p] += var[p];
                    }
                    for (idx, w) in round.weights(&orders) {
                        if let Some((local, e, r)) = eval_map.get(&idx).and_then(Option::as_ref) {
                            if round.exhaustive {
                                sel.add(local, r);
                                for (es, val) in sel.estimate.iter_mut().zip(e) {
                                    *es -= val;
                                }
                            } else {
                                sel.evaluated += 1;
                                sel.add_spectrum(&r.bands.map(|per| per.map(|v| v * w)));
                            }
                        }
                    }
                    break;
                }
                sample.advance(&round);
            }
        }
        let ans = sel.answer_energy();
        if layer_kind != Layer::Aircraft {
            for (tot, val) in other_energy.iter_mut().zip(ans) {
                *tot += val;
            }
        }
    }
    Ok(sels)
}
