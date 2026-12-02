//! Stratified paired-difference estimation over the all-wall `PILOT_RESOLUTION` pilot
//! (`8 -> 16` complete walls via `place::stratify_plan`) and pilot-corrected building percentiles.

use crate::aircraft::FlightPasses;
use crate::building::loudest_and_quietest;
use crate::candidates::{Attributes, DisplayRef};
use crate::distribution::Distribution;
use crate::evaluate::Receiver;
use crate::loudness::Loudness;
use crate::percentiles::Resolution;
use crate::place::Place;
use crate::place::complete_wall::complete_wall_selections;
use crate::place::io::DisplayCache;
use crate::place::percentiles::pilot_corrected_percentiles;
use crate::place::pilot::{ReducedBuilding, WallFinal, WallPilot, build_wall_pilots, finish_wall};
use crate::place::select::PlaceLayer;
use crate::place::stratify_plan::{
    StratumPlan, build_row_map, needs_refinement, nested_systematic_plan,
};
use crate::place::walls::{PilotRays, PreparedRetained};
use crate::selection::total_energy;
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Runs the `PILOT_RESOLUTION` pilot at all `M` walls plus nested `8 -> 16` length-systematic
/// perimeter-stratified complete walls with paired-difference correction in deterministic order,
/// and completes the pilot's loudest and quietest walls for the building's façade extremes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stratified_estimate(
    layers: &[PlaceLayer],
    prepared: &[PreparedRetained],
    layer_energies: &[[f64; PERIODS]; 6],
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
    let mut plan = nested_systematic_plan(&weights, seed, 1);
    let plan_r2 = nested_systematic_plan(&weights, seed, 2);
    let mut keep_rays = vec![false; wall_count];
    for stratum in &plan_r2 {
        for &rx in &stratum.picks {
            keep_rays[rx] = true;
        }
    }
    let (pilots, mut pilot_rays, pilot_layer_curves) = build_wall_pilots(
        layers,
        prepared,
        layer_energies,
        wall_active,
        wall_primary,
        place,
        receivers,
        flight_energy,
        flight_passes,
        flight_spec_db,
        attributes,
        cache,
        &keep_rays,
    )?;
    let complete_wall = |rx: usize, cached_rays: Option<&PilotRays>, parallel_rays: bool| {
        complete_wall_selections(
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
            cached_rays,
            parallel_rays,
        )
    };
    let mut completed: BTreeMap<usize, WallFinal> = BTreeMap::new();
    let mut evaluate_missing =
        |plan: &[StratumPlan], completed: &mut BTreeMap<usize, WallFinal>| -> Result<(), String> {
            let todo: Vec<(usize, Option<PilotRays>)> = plan
                .iter()
                .flat_map(|stratum| stratum.picks.iter().copied())
                .filter(|rx| !completed.contains_key(rx))
                .collect::<BTreeSet<usize>>()
                .into_iter()
                .map(|rx| (rx, pilot_rays[rx].take()))
                .collect();
            if todo.is_empty() {
                return Ok(());
            }
            let parallel_rays = todo.len() < 4;
            let evaluated: Vec<WallFinal> = todo
                .into_par_iter()
                .map(|(rx, cached_rays)| -> Result<WallFinal, String> {
                    let selections = complete_wall(rx, cached_rays.as_ref(), parallel_rays)?;
                    finish_wall(
                        rx,
                        selections,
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

    evaluate_missing(&plan, &mut completed)?;
    if wall_count > completed.len() {
        let row_of_key = build_row_map(&pilots, &completed, cache)?;
        if needs_refinement(&plan, &weights, &pilots, &completed, &row_of_key) {
            plan = plan_r2;
            evaluate_missing(&plan, &mut completed)?;
        }
    }

    // The most and least exposed façades are read at complete walls: the pilot's loudest and
    // quietest walls are completed too where the sample missed them, outside the estimate.
    let mut complete_energies: BTreeMap<usize, [f64; PERIODS]> = completed
        .values()
        .map(|wall| (wall.rx, wall.energy))
        .collect();
    let pilot_levels = pilots.iter().map(|pilot| pilot.lden_energy).enumerate();
    if let Some((loudest, quietest)) = loudest_and_quietest(pilot_levels) {
        let todo: Vec<(usize, Option<PilotRays>)> = BTreeSet::from([loudest, quietest])
            .into_iter()
            .filter(|rx| !completed.contains_key(rx))
            .map(|rx| (rx, pilot_rays[rx].take()))
            .collect();
        let parallel_rays = todo.len() < 4;
        let extremes: Vec<(usize, [f64; PERIODS])> = todo
            .into_par_iter()
            .map(|(rx, cached_rays)| -> Result<_, String> {
                let selections = complete_wall(rx, cached_rays.as_ref(), parallel_rays)?;
                Ok((rx, total_energy(&selections)))
            })
            .collect::<Result<_, _>>()?;
        complete_energies.extend(extremes);
    }

    let layer_heard: [bool; 6] =
        std::array::from_fn(|layer_idx| layer_energies[layer_idx].iter().any(|&v| v > 0.0));

    Ok(combine_stratified(
        &plan,
        &weights,
        layer_heard,
        pilots,
        pilot_layer_curves,
        completed,
        complete_energies,
    ))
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
    complete_energies: BTreeMap<usize, [f64; PERIODS]>,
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
    let mut pilot_all_mix = std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
    let mut pilot_strat_mix =
        std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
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
        for (&key, contributor) in &pilots[rx].contributors {
            let slot = group_energies.entry(key).or_insert([0.0; PERIODS]);
            for (sum, val) in slot.iter_mut().zip(contributor.energy) {
                *sum += weight * val;
            }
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
                .contributors
                .keys()
                .chain(pilot.contributors.keys())
                .copied()
                .collect();
            for key in energy_keys {
                let full_energy = wall
                    .contributors
                    .get(&key)
                    .map_or([0.0; PERIODS], |c| c.energy);
                let pilot_energy = pilot
                    .contributors
                    .get(&key)
                    .map_or([0.0; PERIODS], |c| c.energy);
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
        energy_override: group_energy_map,
        complete_energies,
    }
}

#[cfg(test)]
#[path = "stratify_tests.rs"]
mod tests;
