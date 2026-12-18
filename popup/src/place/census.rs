//! Full-census reduction across all exposed façade receivers of a building (`--exact` or
//! `<= 8` receivers in one parallel wave).

use crate::aircraft::FlightPasses;
use crate::candidates::Attributes;
use crate::distribution::Distribution;
use crate::evaluate::Receiver;
use crate::loudness::Loudness;
use crate::percentiles::{Percentiles, Resolution};
use crate::place::Place;
use crate::place::complete_wall::complete_wall_selections;
use crate::place::io::DisplayCache;
use crate::place::pilot::{ReducedBuilding, WallFinal, finish_wall};
use crate::place::select::PlaceLayer;
use crate::place::walls::PreparedRetained;
use crate::selection::LayerSelection;
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};

/// Evaluates every receiver wall of `place` and aggregates exact length-weighted percentiles,
/// loudness, layer Ndens and contributor shares in deterministic key order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn census_reduce(
    layers: &[PlaceLayer],
    prepared: Option<&[PreparedRetained]>,
    wall_active: &[bool; 6],
    wall_primary: &[bool; 6],
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    flight_energy: &[[f64; PERIODS]],
    flight_passes: &[FlightPasses],
    flight_spec_db: [f64; 24],
    attributes: &Attributes,
    cache: &DisplayCache<'_>,
    exact: bool,
    seed: u64,
) -> Result<ReducedBuilding, String> {
    let wall_count = place.receivers.len();
    let walls: Vec<WallFinal> = if exact {
        let exact_selections: Vec<Vec<LayerSelection>> = (0..wall_count)
            .map(|rx| {
                layers
                    .iter()
                    .map(|l| LayerSelection {
                        layer: l.layer,
                        pending: Vec::new(),
                        energy: l.receivers[rx].energy,
                        estimate: l.receivers[rx].estimate,
                        variance: l.receivers[rx].variance,
                        evaluated: l.receivers[rx].evaluated,
                        covered: l.receivers[rx].covered,
                        // A copy: the building's rows are merged from the receivers' own after.
                        contributors: l.receivers[rx].contributors.clone(),
                        pieces: Vec::new(),
                        spectrum: l.receivers[rx].spectrum,
                    })
                    .collect()
            })
            .collect();
        exact_selections
            .into_par_iter()
            .enumerate()
            .map(|(rx, selections)| {
                finish_wall(
                    rx,
                    selections,
                    flight_energy[rx],
                    &flight_passes[rx],
                    flight_spec_db,
                    cache,
                )
            })
            .collect::<Result<_, _>>()?
    } else {
        let prepared = prepared.expect("prepared");
        let parallel_rays = wall_count < 4;
        (0..wall_count)
            .into_par_iter()
            .map(|rx| -> Result<WallFinal, String> {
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
                    None,
                    parallel_rays,
                )?;
                finish_wall(
                    rx,
                    selections,
                    flight_energy[rx],
                    &flight_passes[rx],
                    flight_spec_db,
                    cache,
                )
            })
            .collect::<Result<_, _>>()?
    };

    let mut mean_sone = [0.0; PERIODS];
    let mut nden_sone = 0.0;
    let mut mix = std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
    let mut layer_nden_sum = [0.0; 6];
    let mut layer_heard = [false; 6];
    let mut aircraft_amount = 0.0;
    let mut rest_amount = 0.0;
    let mut group_amounts: BTreeMap<u64, f64> = BTreeMap::new();
    let mut group_energies: HashMap<u64, [f64; PERIODS]> = HashMap::new();

    for wall in &walls {
        let alpha = place.receivers[wall.rx].weight;
        let weighted_sone = alpha * wall.loudness.nden_sone;
        nden_sone += weighted_sone;
        for period in 0..PERIODS {
            mean_sone[period] += alpha * wall.loudness.mean_sone[period];
            mix[period].add_scaled(&wall.distributions[period], alpha);
        }
        for (layer_idx, opt) in wall.layer_ndens.iter().enumerate() {
            if let Some(value) = opt {
                layer_heard[layer_idx] = true;
                layer_nden_sum[layer_idx] += alpha * value;
            }
        }
        aircraft_amount += weighted_sone * wall.aircraft_share;
        rest_amount += weighted_sone * wall.rest_share;
        for (&key, &share) in &wall.group_shares {
            *group_amounts.entry(key).or_default() += weighted_sone * share;
        }
        for (&key, contributor) in &wall.contributors {
            let slot = group_energies.entry(key).or_insert([0.0; PERIODS]);
            for (sum, val) in slot.iter_mut().zip(contributor.energy) {
                *sum += alpha * val;
            }
        }
    }
    let normalise = |value: f64| {
        if nden_sone > 0.0 {
            value / nden_sone
        } else {
            0.0
        }
    };
    let group_shares: BTreeMap<u64, f64> = group_amounts
        .into_iter()
        .map(|(key, value)| (key, normalise(value)))
        .collect();
    let layer_ndens: [Option<f64>; 6] = std::array::from_fn(|layer_idx| {
        layer_heard[layer_idx].then_some(layer_nden_sum[layer_idx])
    });
    let wall_weights: HashMap<usize, f64> = walls
        .iter()
        .map(|wall| (wall.rx, place.receivers[wall.rx].weight))
        .collect();
    let complete_energies = walls.iter().map(|wall| (wall.rx, wall.energy)).collect();
    Ok(ReducedBuilding {
        percentiles: Percentiles::of(&mix),
        loudness: Loudness {
            mean_sone,
            nden_sone,
        },
        layer_ndens,
        group_shares,
        aircraft_share: normalise(aircraft_amount),
        rest_share_base: normalise(rest_amount),
        complete_walls: walls,
        pilots: Vec::new(),
        pilot_layer_curves: Vec::new(),
        pilot_contributors: Vec::new(),
        wall_weights,
        energy_override: group_energies,
        complete_energies,
    })
}

#[cfg(test)]
#[path = "census_tests.rs"]
mod tests;
