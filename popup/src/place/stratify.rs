//! Stratified paired-difference estimation over the all-wall MAP-resolution pilot (`8 -> 16`
//! complete walls via `place::stratify_plan`) and pilot-corrected building percentiles.

use crate::aircraft::FlightPasses;
use crate::candidates::{Attributes, DisplayRef};
use crate::distribution::Distribution;
use crate::evaluate::Receiver;
use crate::loudness::Loudness;
use crate::percentiles::{Percentiles, Resolution};
use crate::place::Place;
use crate::place::complete_wall::complete_wall_selections;
use crate::place::io::DisplayCache;
use crate::place::pilot::{ReducedBuilding, WallFinal, WallPilot, build_wall_pilots, finish_wall};
use crate::place::select::PlaceLayer;
use crate::place::stratify_plan::{
    StratumPlan, build_row_map, needs_refinement, nested_systematic_plan,
};
use crate::place::walls::PreparedRetained;
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Runs MAP-resolution pilot at all `M` walls plus nested `8 -> 16` length-systematic
/// perimeter-stratified complete walls with paired-difference correction in deterministic order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stratified_estimate(
    layers: &[PlaceLayer],
    prepared: &[PreparedRetained],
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
    let wall_count = place.receivers.len();
    let weights: Vec<f64> = place.receivers.iter().map(|r| r.weight).collect();
    let plan_r2 = nested_systematic_plan(&weights, seed, 2);
    let mut keep_states = vec![false; wall_count];
    for stratum in &plan_r2 {
        for &rx in &stratum.picks {
            keep_states[rx] = true;
        }
    }
    let (pilots, mut pilot_states, pilot_layer_curves) = build_wall_pilots(
        layers,
        prepared,
        wall_active,
        wall_primary,
        place,
        receivers,
        flight_energy,
        flight_passes,
        flight_spec_db,
        attributes,
        cache,
        &keep_states,
    )?;
    let mut completed: BTreeMap<usize, WallFinal> = BTreeMap::new();
    let mut evaluate_missing =
        |plan: &[StratumPlan], completed: &mut BTreeMap<usize, WallFinal>| -> Result<(), String> {
            let todo: Vec<(usize, Option<crate::place::walls::PilotWallState>)> = plan
                .iter()
                .flat_map(|stratum| stratum.picks.iter().copied())
                .filter(|rx| !completed.contains_key(rx))
                .collect::<BTreeSet<usize>>()
                .into_iter()
                .map(|rx| (rx, pilot_states[rx].take()))
                .collect();
            if todo.is_empty() {
                return Ok(());
            }
            let parallel_inner = todo.len() < 4;
            let evaluated: Vec<WallFinal> = todo
                .into_par_iter()
                .map(|(rx, saved)| -> Result<WallFinal, String> {
                    let selections = complete_wall_selections(
                        layers,
                        prepared,
                        wall_active,
                        wall_primary,
                        place,
                        &receivers[rx],
                        rx,
                        flight_energy[rx],
                        attributes,
                        seed,
                        saved,
                        parallel_inner,
                    )?;
                    finish_wall(
                        rx,
                        &selections,
                        flight_energy[rx],
                        &flight_passes[rx],
                        flight_spec_db,
                        cache,
                    )
                })
                .collect::<Result<_, _>>()?;
            for wall in evaluated {
                completed.insert(wall.rx, wall);
            }
            Ok(())
        };

    let mut plan = nested_systematic_plan(&weights, seed, 1);
    evaluate_missing(&plan, &mut completed)?;
    if wall_count > completed.len() {
        let row_of_key = build_row_map(&pilots, &completed, cache)?;
        if needs_refinement(&plan, &weights, &pilots, &completed, &row_of_key) {
            plan = plan_r2;
            evaluate_missing(&plan, &mut completed)?;
        }
    }

    let mut layer_heard = [false; 6];
    for (layer_idx, layer) in layers.iter().enumerate() {
        if layer.mean_energy(place).iter().any(|&v| v > 0.0) {
            layer_heard[layer_idx] = true;
        }
    }

    Ok(combine_stratified(
        &plan,
        &weights,
        layer_heard,
        pilots,
        pilot_layer_curves,
        completed,
    ))
}

/// Computes pilot-corrected percentiles for each period in exceedance-probability (CDF) space:
/// `G_hat(L) = clamp(G_pilot_all(L) + G_full_strat(L) - G_pilot_strat(L), 0, 1)` on the 0.5 dB
/// click grid, projected symmetrically to monotone non-increasing. At the crossing bin, reads
/// `full_strat`'s exact bin intensity (so when the pilot correction cancels, every percentile—
/// including steady or below-grid levels—reproduces `Percentiles::of(full_strat)` identically).
fn pilot_corrected_percentiles(
    pilot_all: &[Distribution; PERIODS],
    pilot_strat: &[Distribution; PERIODS],
    full_strat: &[Distribution; PERIODS],
) -> Percentiles {
    let bin_db = Resolution::CLICK.bin_db;
    let mut l5 = [f64::NEG_INFINITY; PERIODS];
    let mut l10 = [f64::NEG_INFINITY; PERIODS];
    let mut l50 = [f64::NEG_INFINITY; PERIODS];
    let mut l90 = [f64::NEG_INFINITY; PERIODS];
    for period in 0..PERIODS {
        let g_pilot_all = pilot_all[period].exceedance_curve(bin_db);
        let g_pilot_strat = pilot_strat[period].exceedance_curve(bin_db);
        let g_full_strat = full_strat[period].exceedance_curve(bin_db);
        let len = g_full_strat.len();
        // When the pilot correction cancels across the curve (including steady or below-grid
        // levels at every wall), return the exact distribution reader directly.
        if (0..len).all(|b| (g_pilot_all[b] - g_pilot_strat[b]).abs() <= 1e-9) {
            l90[period] = full_strat[period].exceeded_db(0.90);
            l50[period] = full_strat[period].exceeded_db(0.50);
            l10[period] = full_strat[period].exceeded_db(0.10);
            l5[period] = full_strat[period].exceeded_db(0.05);
            continue;
        }
        let raw: Vec<f64> = (0..len)
            .map(|b| (g_pilot_all[b] + (g_full_strat[b] - g_pilot_strat[b])).clamp(0.0, 1.0))
            .collect();
        let mut upper = vec![0.0; len];
        let mut run_max = 0.0f64;
        for b in (0..len).rev() {
            run_max = run_max.max(raw[b]);
            upper[b] = run_max;
        }
        let mut lower = vec![0.0; len];
        let mut run_min = 1.0f64;
        for b in 0..len {
            run_min = run_min.min(raw[b]);
            lower[b] = run_min;
        }
        let mono: Vec<f64> = (0..len).map(|b| 0.5 * (upper[b] + lower[b])).collect();
        let read_exceeded = |exceeded: f64| -> f64 {
            let threshold = exceeded * (1.0 - 1e-12);
            for b in (0..len).rev() {
                if mono[b] > threshold {
                    if b == 0 {
                        return full_strat[period]
                            .bin_level_db(0)
                            .or_else(|| pilot_all[period].bin_level_db(0))
                            .unwrap_or(crate::distribution::LEVEL_MIN_DB);
                    }
                    let g_lo = mono[b];
                    let g_hi = if b + 1 < len { mono[b + 1] } else { 0.0 };
                    let lo_db = crate::distribution::LEVEL_MIN_DB + (b as f64 - 0.5) * bin_db;
                    let frac = if g_lo > g_hi {
                        ((g_lo - exceeded) / (g_lo - g_hi)).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    return lo_db + frac * bin_db;
                }
            }
            f64::NEG_INFINITY
        };
        l90[period] = read_exceeded(0.90);
        l50[period] = read_exceeded(0.50);
        l10[period] = read_exceeded(0.10);
        l5[period] = read_exceeded(0.05);
    }
    Percentiles { l5, l10, l50, l90 }
}

/// Applies the stratified paired-difference corrections once across all strata, then clamps
/// non-negative energies and shares once at the end.
fn combine_stratified(
    plan: &[StratumPlan],
    weights: &[f64],
    mut layer_heard: [bool; 6],
    pilots: Vec<WallPilot>,
    pilot_layer_curves: Vec<(tiles::sources::Layer, [crate::loudness::Curve; PERIODS])>,
    completed: BTreeMap<usize, WallFinal>,
) -> ReducedBuilding {
    let mut nden_sone: f64 = weights
        .iter()
        .enumerate()
        .map(|(rx, &weight)| weight * pilots[rx].total_nden)
        .sum();
    let mut mean_sone: [f64; PERIODS] = std::array::from_fn(|period| {
        weights
            .iter()
            .enumerate()
            .map(|(rx, &weight)| weight * pilots[rx].mean_sone[period])
            .sum()
    });
    let mut layer_nden_values: [f64; 6] = std::array::from_fn(|layer_idx| {
        weights
            .iter()
            .enumerate()
            .map(|(rx, &weight)| weight * pilots[rx].layer_nden[layer_idx])
            .sum()
    });
    let mut pilot_all_mix = std::array::from_fn(|_| Distribution::empty(Resolution::MAP.bin_db));
    let mut pilot_strat_mix = std::array::from_fn(|_| Distribution::empty(Resolution::MAP.bin_db));
    let mut full_strat_mix = std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
    let mut group_amounts: BTreeMap<u64, f64> = BTreeMap::new();
    let mut group_energies: BTreeMap<u64, [f64; PERIODS]> = BTreeMap::new();
    let mut pilot_contributors_map: BTreeMap<u64, crate::update::Contributor> = BTreeMap::new();
    let mut aircraft_amount = 0.0;
    let mut rest_amount = 0.0;

    for (rx, &weight) in weights.iter().enumerate() {
        for (dst_mix, src_dist) in pilot_all_mix.iter_mut().zip(&pilots[rx].distributions) {
            dst_mix.add_scaled(src_dist, weight);
        }
        for (&key, &amount) in &pilots[rx].group_amount {
            *group_amounts.entry(key).or_default() += weight * amount;
        }
        for (&key, &energy) in &pilots[rx].group_energy {
            let slot = group_energies.entry(key).or_insert([0.0; PERIODS]);
            for (sum, val) in slot.iter_mut().zip(energy) {
                *sum += weight * val;
            }
        }
        for (&key, contributor) in &pilots[rx].contributors {
            pilot_contributors_map
                .entry(key)
                .and_modify(|existing| {
                    existing.distance_m = existing.distance_m.min(contributor.distance_m);
                    existing.slant_distance_m =
                        existing.slant_distance_m.min(contributor.slant_distance_m);
                    let order = |d: DisplayRef| (d.ring, d.tile, d.attribute);
                    if contributor.display_lden > existing.display_lden
                        || (contributor.display_lden == existing.display_lden
                            && order(contributor.display) < order(existing.display))
                    {
                        existing.display = contributor.display;
                        existing.display_lden = contributor.display_lden;
                    }
                })
                .or_insert_with(|| contributor.clone());
        }
        aircraft_amount += weight * pilots[rx].aircraft_amount;
        rest_amount += weight * pilots[rx].rest_amount;
    }

    let mut wall_weights: HashMap<usize, f64> = HashMap::new();
    for stratum in plan {
        for (rx, draw_weight) in stratum.draw_weights(weights) {
            *wall_weights.entry(rx).or_default() += draw_weight;
            let wall = &completed[&rx];
            let pilot = &pilots[rx];
            nden_sone += draw_weight * (wall.loudness.nden_sone - pilot.total_nden);
            for period in 0..PERIODS {
                mean_sone[period] +=
                    draw_weight * (wall.loudness.mean_sone[period] - pilot.mean_sone[period]);
                pilot_strat_mix[period].add_scaled(&pilot.distributions[period], draw_weight);
                full_strat_mix[period].add_scaled(&wall.distributions[period], draw_weight);
            }
            for (layer_idx, opt) in wall.layer_ndens.iter().enumerate() {
                let full_layer = opt.unwrap_or(0.0);
                if opt.is_some() {
                    layer_heard[layer_idx] = true;
                }
                layer_nden_values[layer_idx] +=
                    draw_weight * (full_layer - pilot.layer_nden[layer_idx]);
            }
            aircraft_amount += draw_weight
                * (wall.loudness.nden_sone * wall.aircraft_share - pilot.aircraft_amount);
            rest_amount +=
                draw_weight * (wall.loudness.nden_sone * wall.rest_share - pilot.rest_amount);

            let amount_keys: BTreeSet<u64> = wall
                .group_shares
                .keys()
                .chain(pilot.group_amount.keys())
                .copied()
                .collect();
            for key in amount_keys {
                let full_amount =
                    wall.loudness.nden_sone * wall.group_shares.get(&key).copied().unwrap_or(0.0);
                let pilot_amount = pilot.group_amount.get(&key).copied().unwrap_or(0.0);
                *group_amounts.entry(key).or_default() +=
                    draw_weight * (full_amount - pilot_amount);
            }
            let energy_keys: BTreeSet<u64> = wall
                .group_energies
                .keys()
                .chain(pilot.group_energy.keys())
                .copied()
                .collect();
            for key in energy_keys {
                let full_energy = wall
                    .group_energies
                    .get(&key)
                    .copied()
                    .unwrap_or([0.0; PERIODS]);
                let pilot_energy = pilot
                    .group_energy
                    .get(&key)
                    .copied()
                    .unwrap_or([0.0; PERIODS]);
                let slot = group_energies.entry(key).or_insert([0.0; PERIODS]);
                for period in 0..PERIODS {
                    slot[period] += draw_weight * (full_energy[period] - pilot_energy[period]);
                }
            }
        }
    }

    nden_sone = nden_sone.max(0.0);
    for value in &mut mean_sone {
        *value = value.max(0.0);
    }
    aircraft_amount = aircraft_amount.max(0.0);
    rest_amount = rest_amount.max(0.0);
    for value in group_amounts.values_mut() {
        *value = value.max(0.0);
    }
    for energy in group_energies.values_mut() {
        for value in energy {
            *value = value.max(0.0);
        }
    }
    let total_amount: f64 = group_amounts.values().sum::<f64>() + aircraft_amount + rest_amount;
    let normalise = |value: f64| {
        if total_amount > 0.0 {
            value / total_amount
        } else {
            0.0
        }
    };
    let group_shares: BTreeMap<u64, f64> = group_amounts
        .into_iter()
        .map(|(key, value)| (key, normalise(value)))
        .collect();
    let group_energy_map: HashMap<u64, [f64; PERIODS]> = group_energies.into_iter().collect();
    let layer_ndens: [Option<f64>; 6] = std::array::from_fn(|layer_idx| {
        layer_heard[layer_idx].then_some(layer_nden_values[layer_idx].max(0.0))
    });

    ReducedBuilding {
        percentiles: pilot_corrected_percentiles(&pilot_all_mix, &pilot_strat_mix, &full_strat_mix),
        loudness: Loudness {
            mean_sone,
            nden_sone,
        },
        layer_ndens,
        group_shares,
        aircraft_share: normalise(aircraft_amount),
        rest_share_base: normalise(rest_amount),
        complete_walls: completed.into_values().collect(),
        pilots,
        pilot_layer_curves,
        pilot_contributors: pilot_contributors_map.into_values().collect(),
        wall_weights,
        energy_override: Some(group_energy_map),
    }
}

#[cfg(test)]
#[path = "stratify_tests.rs"]
mod tests;
