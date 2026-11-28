//! Nested perimeter-stratified wall selection (`8 -> 16` with 100 % reuse) and deterministic
//! paired-difference estimation over the MAP-resolution pilot at all `M` walls.

use crate::aircraft::FlightPasses;
use crate::candidates::Attributes;
use crate::distribution::Distribution;
use crate::evaluate::Receiver;
use crate::loudness::Loudness;
use crate::percentiles::{Percentiles, Resolution};
use crate::place::Place;
use crate::place::io::DisplayCache;
use crate::place::pilot::{ReducedBuilding, WallFinal, build_wall_pilots, finish_wall_from_sels};
use crate::place::select::PlaceLayer;
use crate::place::walls::{PreparedRetained, complete_wall_selections};
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Refine nested perimeter-stratified walls (`8 -> 16`) when 2*SE exceeds 1.5 % Nden or 1.5 pp share.
const REFINE_NDEN_TOL: f64 = 0.015;
const REFINE_SHARE_TOL: f64 = 0.015;

/// Nested equal-perimeter-length stratified wall plans (`level 1`: 8 walls in 4 quarters,
/// `level 2`: 16 walls in 4 quarters). Level 1 is a strict subset of level 2 (100 % reuse).
fn nested_stratified_walls(place: &Place, level: usize) -> Vec<(f64, Vec<usize>, usize)> {
    let m = place.receivers.len();
    let (n_strata, slots): (usize, &[usize]) = match level {
        1 => (4, &[1, 3, 5, 7, 9, 11, 13, 15]),
        _ => (4, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]),
    };
    let mut q16 = [0usize; 16];
    let mut cum = 0.0;
    let mut rx_bounds = Vec::with_capacity(m);
    for r in &place.receivers {
        cum += r.weight;
        rx_bounds.push(cum);
    }
    for (j, slot) in q16.iter_mut().enumerate() {
        let target = (2 * j + 1) as f64 / 32.0 * cum;
        *slot = rx_bounds.partition_point(|&c| c < target).min(m - 1);
    }
    let mut strata: Vec<Vec<usize>> = vec![Vec::new(); n_strata];
    let mut pos = 0.0;
    for rx in 0..m {
        let mid = pos + 0.5 * place.receivers[rx].weight;
        let h = ((mid * n_strata as f64).floor() as usize).min(n_strata - 1);
        strata[h].push(rx);
        pos += place.receivers[rx].weight;
    }
    let per_stratum = slots.len() / n_strata;
    strata
        .into_iter()
        .enumerate()
        .filter(|(_, s)| !s.is_empty())
        .map(|(h, s)| {
            let w_h: f64 = s.iter().map(|&rx| place.receivers[rx].weight).sum();
            let n_h = s.len();
            let mut picked = Vec::with_capacity(per_stratum.min(n_h));
            let mut used = BTreeSet::new();
            for &slot in &slots[h * per_stratum..(h + 1) * per_stratum] {
                let cand = q16[slot];
                if s.contains(&cand) && used.insert(cand) {
                    picked.push(cand);
                }
            }
            for &rx in &s {
                if picked.len() >= per_stratum.min(n_h) {
                    break;
                }
                if used.insert(rx) {
                    picked.push(rx);
                }
            }
            (w_h, picked, n_h)
        })
        .collect()
}

/// Runs Variant A: MAP-resolution pilot at all `M` walls + nested `8 -> 16` perimeter-stratified
/// complete walls with paired-difference correction in deterministic `BTreeMap` order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stratified_estimate(
    layers: &[PlaceLayer],
    prep: &[PreparedRetained],
    wall_active: &[bool; 6],
    wall_primary: &[bool; 6],
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    flight_energy: &[[f64; PERIODS]],
    flight_passes: &[FlightPasses],
    flight_spec_db: [f64; 24],
    attributes: &Attributes,
    cache: &DisplayCache<'_>,
    seed: u64,
) -> Result<ReducedBuilding, String> {
    let m = place.receivers.len();
    let pilots = build_wall_pilots(
        layers,
        prep,
        wall_active,
        wall_primary,
        place,
        receivers,
        flight_energy,
        flight_passes,
        flight_spec_db,
        attributes,
        cache,
    )?;
    let mut completed: BTreeMap<usize, WallFinal> = BTreeMap::new();
    let eval_new =
        |indices: &[usize], completed: &mut BTreeMap<usize, WallFinal>| -> Result<(), String> {
            let todo: Vec<usize> = indices
                .iter()
                .copied()
                .filter(|rx| !completed.contains_key(rx))
                .collect();
            if todo.is_empty() {
                return Ok(());
            }
            let done: Vec<WallFinal> = todo
                .into_par_iter()
                .map(|rx| -> Result<WallFinal, String> {
                    let sels = complete_wall_selections(
                        layers,
                        prep,
                        wall_active,
                        wall_primary,
                        place,
                        &receivers[rx],
                        rx,
                        flight_energy[rx],
                        attributes,
                        seed,
                    )?;
                    finish_wall_from_sels(
                        rx,
                        &sels,
                        flight_energy[rx],
                        &flight_passes[rx],
                        flight_spec_db,
                        cache,
                    )
                })
                .collect::<Result<_, _>>()?;
            for wf in done {
                completed.insert(wf.rx, wf);
            }
            Ok(())
        };

    let pilot_mean_nden: f64 = place
        .receivers
        .iter()
        .enumerate()
        .map(|(rx, r)| r.weight * pilots[rx].total_nden)
        .sum();
    let mut pilot_group_totals: BTreeMap<u64, f64> = BTreeMap::new();
    for (rx, r) in place.receivers.iter().enumerate() {
        for (&k, &a) in &pilots[rx].group_amount {
            *pilot_group_totals.entry(k).or_default() += r.weight * a;
        }
    }
    let mut top_keys: Vec<(u64, f64)> = pilot_group_totals.into_iter().collect();
    top_keys.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    top_keys.truncate(5);

    let needs_more = |plan: &[(f64, Vec<usize>, usize)],
                      completed: &BTreeMap<usize, WallFinal>|
     -> bool {
        let (mut corr_nden, mut var_nden) = (0.0, 0.0);
        let mut var_top = vec![0.0; top_keys.len()];
        for (w_h, picked, n_h) in plan {
            let diffs: Vec<f64> = picked
                .iter()
                .map(|&rx| completed[&rx].loudness.nden_sone - pilots[rx].total_nden)
                .collect();
            let k = diffs.len() as f64;
            let mean_d = diffs.iter().sum::<f64>() / k;
            corr_nden += w_h * mean_d;
            if diffs.len() > 1 {
                let s2 = diffs.iter().map(|d| (d - mean_d).powi(2)).sum::<f64>() / (k - 1.0);
                let fpc = (1.0 - k / *n_h as f64).max(0.0);
                var_nden += w_h * w_h * fpc * s2 / k;
                for (ti, &(key, _)) in top_keys.iter().enumerate() {
                    let gds: Vec<f64> = picked
                        .iter()
                        .map(|&rx| {
                            let wf = &completed[&rx];
                            let full_a = wf.loudness.nden_sone
                                * wf.group_shares.get(&key).copied().unwrap_or(0.0);
                            let pil_a = pilots[rx].group_amount.get(&key).copied().unwrap_or(0.0);
                            full_a - pil_a
                        })
                        .collect();
                    let gm = gds.iter().sum::<f64>() / k;
                    let gs2 = gds.iter().map(|d| (d - gm).powi(2)).sum::<f64>() / (k - 1.0);
                    var_top[ti] += w_h * w_h * fpc * gs2 / k;
                }
            }
        }
        let est = (pilot_mean_nden + corr_nden).max(0.0);
        let max_share_se2 = if est > 0.0 {
            var_top
                .iter()
                .map(|&v| 2.0 * v.sqrt() / est)
                .fold(0.0f64, f64::max)
        } else {
            0.0
        };
        2.0 * var_nden.sqrt() > REFINE_NDEN_TOL * est || max_share_se2 > REFINE_SHARE_TOL
    };

    let mut plan = nested_stratified_walls(place, 1);
    let round1: Vec<usize> = plan
        .iter()
        .flat_map(|(_, ps, _)| ps.iter().copied())
        .collect();
    eval_new(&round1, &mut completed)?;
    if needs_more(&plan, &completed) && m > completed.len() {
        plan = nested_stratified_walls(place, 2);
        let round2: Vec<usize> = plan
            .iter()
            .flat_map(|(_, ps, _)| ps.iter().copied())
            .collect();
        eval_new(&round2, &mut completed)?;
    }

    let mut nden_sone = pilot_mean_nden;
    let mut mean_sone: [f64; PERIODS] = std::array::from_fn(|p| {
        place
            .receivers
            .iter()
            .enumerate()
            .map(|(rx, r)| r.weight * pilots[rx].mean_sone[p])
            .sum()
    });
    let mut layer_nden_val: [f64; 6] = std::array::from_fn(|li| {
        place
            .receivers
            .iter()
            .enumerate()
            .map(|(rx, r)| r.weight * pilots[rx].layer_nden[li])
            .sum()
    });
    let mut mix = std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
    let mut g_amount: BTreeMap<u64, f64> = BTreeMap::new();
    let mut ac_amount = 0.0;
    let mut rest_amount = 0.0;
    let mut g_energy: BTreeMap<u64, [f64; PERIODS]> = BTreeMap::new();

    for (rx, r) in place.receivers.iter().enumerate() {
        for (&k, &a) in &pilots[rx].group_amount {
            *g_amount.entry(k).or_default() += r.weight * a;
        }
        for (&k, &e) in &pilots[rx].group_energy {
            let slot = g_energy.entry(k).or_insert([0.0; PERIODS]);
            for (s, v) in slot.iter_mut().zip(e) {
                *s += r.weight * v;
            }
        }
        ac_amount += r.weight * pilots[rx].aircraft_amount;
        rest_amount += r.weight * pilots[rx].rest_amount;
    }

    let mut layer_heard = [false; 6];
    for (li, l) in layers.iter().enumerate() {
        if l.mean_energy(place).iter().any(|&v| v > 0.0) {
            layer_heard[li] = true;
        }
    }
    for (w_h, picked, _) in &plan {
        let cell_w = w_h / picked.len() as f64;
        let mut g_diff: BTreeMap<u64, f64> = BTreeMap::new();
        let mut e_diff: BTreeMap<u64, [f64; PERIODS]> = BTreeMap::new();
        for &rx in picked {
            let wf = &completed[&rx];
            let pi = &pilots[rx];
            nden_sone += cell_w * (wf.loudness.nden_sone - pi.total_nden);
            for p in 0..PERIODS {
                mean_sone[p] += cell_w * (wf.loudness.mean_sone[p] - pi.mean_sone[p]);
                mix[p].add_scaled(&wf.distributions[p], cell_w);
            }
            for (li, opt) in wf.layer_ndens.iter().enumerate() {
                let full_l = opt.unwrap_or(0.0);
                if opt.is_some() {
                    layer_heard[li] = true;
                }
                layer_nden_val[li] += cell_w * (full_l - pi.layer_nden[li]);
            }
            ac_amount += cell_w * (wf.loudness.nden_sone * wf.aircraft_share - pi.aircraft_amount);
            rest_amount += cell_w * (wf.loudness.nden_sone * wf.rest_share - pi.rest_amount);

            let keys: BTreeSet<u64> = wf
                .group_shares
                .keys()
                .chain(pi.group_amount.keys())
                .copied()
                .collect();
            for key in keys {
                let full_a =
                    wf.loudness.nden_sone * wf.group_shares.get(&key).copied().unwrap_or(0.0);
                let pil_a = pi.group_amount.get(&key).copied().unwrap_or(0.0);
                *g_diff.entry(key).or_default() += cell_w * (full_a - pil_a);
            }
            let e_keys: BTreeSet<u64> = wf
                .group_energies
                .keys()
                .chain(pi.group_energy.keys())
                .copied()
                .collect();
            for key in e_keys {
                let full_e = wf
                    .group_energies
                    .get(&key)
                    .copied()
                    .unwrap_or([0.0; PERIODS]);
                let pil_e = pi.group_energy.get(&key).copied().unwrap_or([0.0; PERIODS]);
                let slot = e_diff.entry(key).or_insert([0.0; PERIODS]);
                for p in 0..PERIODS {
                    slot[p] += cell_w * (full_e[p] - pil_e[p]);
                }
            }
        }
        for (k, d) in g_diff {
            *g_amount.entry(k).or_default() += d;
        }
        for (k, d) in e_diff {
            let slot = g_energy.entry(k).or_insert([0.0; PERIODS]);
            for (s, v) in slot.iter_mut().zip(d) {
                *s = (*s + v).max(0.0);
            }
        }
    }
    nden_sone = nden_sone.max(0.0);
    for v in &mut mean_sone {
        *v = v.max(0.0);
    }
    ac_amount = ac_amount.max(0.0);
    rest_amount = rest_amount.max(0.0);
    for v in g_amount.values_mut() {
        *v = v.max(0.0);
    }
    let sum_a: f64 = g_amount.values().sum::<f64>() + ac_amount + rest_amount;
    let norm = |v: f64| if sum_a > 0.0 { v / sum_a } else { 0.0 };
    let group_shares: HashMap<u64, f64> = g_amount.into_iter().map(|(k, v)| (k, norm(v))).collect();
    let g_energy_map: HashMap<u64, [f64; PERIODS]> = g_energy.into_iter().collect();
    let layer_ndens: [Option<f64>; 6] =
        std::array::from_fn(|li| layer_heard[li].then_some(layer_nden_val[li].max(0.0)));
    let mut wall_weights: HashMap<usize, f64> = HashMap::new();
    for (w_h, picked, _) in &plan {
        let cell_w = w_h / picked.len() as f64;
        for &rx in picked {
            wall_weights.insert(rx, cell_w);
        }
    }
    Ok(ReducedBuilding {
        percentiles: Percentiles::of(&mix),
        loudness: Loudness {
            mean_sone,
            nden_sone,
        },
        layer_ndens,
        group_shares,
        aircraft_share: norm(ac_amount),
        rest_share_base: norm(rest_amount),
        complete_walls: completed.into_values().collect(),
        wall_weights,
        energy_override: Some(g_energy_map),
    })
}
