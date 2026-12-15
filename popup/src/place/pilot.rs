//! Complete-wall loudness and share evaluation (`Resolution::CLICK`) plus the all-wall pilot
//! (`PILOT_RESOLUTION`: 0.5 dB level grid with `MAP` hour groups, `MAP` 2 dB share grid) for
//! stratified paired-difference estimation.

use crate::aircraft::FlightPasses;
use crate::candidates::Attributes;
use crate::distribution::Distribution;
use crate::evaluate::Receiver;
use crate::loudness::{
    FlightSound, LayerSound, Loudness, curves, layer_curves, layer_sounds, place_loudness,
};
use crate::percentiles::{Group, Line, Percentiles, Resolution, click_lines};
use crate::place::Place;
use crate::place::io::DisplayCache;
use crate::place::select::PlaceLayer;
use crate::place::wall_pilot::pilot_wall_selections;
use crate::place::walls::{PilotRays, PilotWallOutput, PreparedRetained};
use crate::selection::{LayerSelection, total_energy};
use crate::shares::row_shares;
use crate::update::{Contributor, all_contributors, listed};
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use tiles::sources::Layer;

/// Complete loudness, shares and contributor data computed at one receiver.
pub(crate) struct WallFinal {
    pub rx: usize,
    pub loudness: Loudness,
    pub distributions: [Distribution; PERIODS],
    pub layer_ndens: [Option<f64>; 6],
    pub layer_curves: Vec<(Layer, [crate::loudness::Curve; PERIODS])>,
    pub group_shares: BTreeMap<u64, f64>,
    pub contributors: BTreeMap<u64, Contributor>,
    pub aircraft_share: f64,
    pub rest_share: f64,
    /// Its level, every layer together, per period.
    pub energy: [f64; PERIODS],
}

/// Reduced building-level loudness, percentiles, shares and complete-wall summaries.
pub(crate) struct ReducedBuilding {
    pub percentiles: Percentiles,
    pub loudness: Loudness,
    pub layer_ndens: [Option<f64>; 6],
    pub group_shares: BTreeMap<u64, f64>,
    pub aircraft_share: f64,
    pub rest_share_base: f64,
    pub complete_walls: Vec<WallFinal>,
    pub pilots: Vec<WallPilot>,
    pub pilot_layer_curves: Vec<(Layer, [crate::loudness::Curve; PERIODS])>,
    pub pilot_contributors: Vec<Contributor>,
    pub wall_weights: HashMap<usize, f64>,
    pub energy_override: HashMap<u64, [f64; PERIODS]>,
    /// The level per period of every wall evaluated completely, by receiver: each wall of a
    /// census; the sample and the pilot's loudest and quietest walls of a stratified building.
    pub complete_energies: BTreeMap<usize, [f64; PERIODS]>,
}

/// Pilot level-distribution resolution: CLICK's 0.5 dB grid with MAP's grouped hours so every
/// pilot wall natively shares the completed walls' level grid (exact cancellation with no
/// rebinning for steady levels, discrete events, weather states, and moving lines alike).
pub(crate) const PILOT_RESOLUTION: Resolution = Resolution {
    bin_db: Resolution::CLICK.bin_db,
    hour_groups: Resolution::MAP.hour_groups,
};

/// Loudness, level-distribution (`PILOT_RESOLUTION`) and share (`Resolution::MAP.bin_db`) pilot
/// computed at every wall `0..M-1`.
pub(crate) struct WallPilot {
    pub total_nden: f64,
    pub mean_sone: [f64; PERIODS],
    pub distributions: [Distribution; PERIODS],
    pub layer_nden: [f64; 6],
    pub group_amount: BTreeMap<u64, f64>,
    pub contributors: BTreeMap<u64, Contributor>,
    pub aircraft_amount: f64,
    pub rest_amount: f64,
    /// Its Lden energy, every layer together: which walls are completed for the building's most
    /// and least exposed façades (alone it reads a quiet wall up to 4 dB low).
    pub lden_energy: f64,
}

pub(crate) fn finish_wall(
    rx: usize,
    selections: Vec<LayerSelection>,
    flight_energy: [f64; PERIODS],
    flight_passes: &FlightPasses,
    flight_spec_db: [f64; 24],
    cache: &DisplayCache<'_>,
) -> Result<WallFinal, String> {
    let flight_lines = Line::flight_passes(flight_passes);
    let passes_fn = |g: &Group| cache.passes(g);
    let (lines, steady) = click_lines(&selections, &flight_lines, &passes_fn)?;
    let flight_sound = FlightSound {
        energy: flight_energy,
        spectrum_db: Some(flight_spec_db),
    };
    let energy = total_energy(&selections);
    let sounds = layer_sounds(&selections);
    let place_curves = curves(&sounds, &flight_sound);
    let own_layer_curves = layer_curves(&sounds, &flight_sound);
    let mut groups: Vec<Group> = selections
        .iter()
        .flat_map(|s| s.contributors.values())
        .map(Contributor::group)
        .collect();
    groups.sort_unstable_by_key(|g| g.key);
    let place = place_loudness(
        &groups,
        &sounds,
        (&place_curves, &own_layer_curves),
        &flight_lines,
        &passes_fn,
        Resolution::CLICK,
    )?;
    let mut heard: Vec<&Contributor> = all_contributors(&selections)
        .filter(|c| listed(c))
        .collect();
    heard.sort_unstable_by_key(|c| c.group_key);
    let shares = row_shares(
        &selections,
        &heard,
        (&lines, steady),
        &place_curves,
        Resolution::CLICK.bin_db,
    );
    let mut group_shares = BTreeMap::new();
    for (c, s) in heard.iter().zip(shares.listed) {
        group_shares.insert(c.group_key, s);
    }
    let mut contributors = BTreeMap::new();
    for sel in selections
        .into_iter()
        .filter(|s| s.layer != Layer::Aircraft)
    {
        for (key, c) in sel.contributors {
            contributors.insert(key, c);
        }
    }
    let mut layer_ndens = [None; 6];
    for (layer, opt) in place.layers {
        layer_ndens[layer as usize] = opt;
    }
    Ok(WallFinal {
        rx,
        loudness: place.place,
        distributions: place.distributions,
        layer_ndens,
        layer_curves: own_layer_curves,
        group_shares,
        contributors,
        aircraft_share: shares.aircraft,
        rest_share: shares.rest,
        energy,
    })
}

/// Outputs of `build_wall_pilots`: per-wall pilots, cached pilot ray results for the planned
/// Round-1 and Round-2 picks, and the building-level per-layer loudness curves shared across pilot
/// evaluations.
pub(crate) type BuiltPilots = (
    Vec<WallPilot>,
    Vec<Option<PilotRays>>,
    Vec<(Layer, [crate::loudness::Curve; PERIODS])>,
);

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_wall_pilots(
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
    keep_rays: &[bool],
) -> Result<BuiltPilots, String> {
    let wall_count = place.receivers.len();
    let mut pilot_outputs: Vec<PilotWallOutput> = (0..wall_count)
        .into_par_iter()
        .map(|rx| {
            pilot_wall_selections(
                layers,
                prepared,
                wall_active,
                wall_primary,
                place,
                &receivers[rx],
                rx,
                flight_energy[rx],
                attributes,
                keep_rays[rx],
            )
        })
        .collect::<Result<_, _>>()?;

    let building_sounds: Vec<LayerSound> = layers
        .iter()
        .enumerate()
        .map(|(li, layer)| {
            let mut spec = layer.mean_spectrum;
            for (rx, sel) in layer.receivers.iter().enumerate() {
                let w = place.receivers[rx].weight;
                for (dst, src) in spec.iter_mut().zip(sel.spectrum) {
                    for (s, v) in dst.iter_mut().zip(src) {
                        *s += w * v;
                    }
                }
            }
            LayerSound {
                layer: layer.layer,
                energy: layer_energies[li],
                spectrum: spec,
            }
        })
        .collect();
    let mean_flight_energy: [f64; PERIODS] = std::array::from_fn(|period| {
        place
            .receivers
            .iter()
            .enumerate()
            .map(|(rx, r)| r.weight * flight_energy[rx][period])
            .sum()
    });
    let building_flight = FlightSound {
        energy: mean_flight_energy,
        spectrum_db: Some(flight_spec_db),
    };
    let building_curves = curves(&building_sounds, &building_flight);
    let building_layer_curves = layer_curves(&building_sounds, &building_flight);

    let weights: Vec<f64> = place.receivers.iter().map(|r| r.weight).collect();
    spread_pilot_far_deficit(
        &mut pilot_outputs,
        wall_active,
        layer_energies,
        &weights,
        flight_energy,
    );

    let results: Vec<(WallPilot, Option<PilotRays>)> = pilot_outputs
        .into_par_iter()
        .enumerate()
        .map(
            |(rx, state)| -> Result<(WallPilot, Option<PilotRays>), String> {
                let lden_energy = physics::bands::lden_energy(&total_energy(&state.selections));
                let flight_lines = Line::flight_passes(&flight_passes[rx]);
                let passes_fn = |g: &Group| cache.passes(g);
                let (lines, steady) = click_lines(&state.selections, &flight_lines, &passes_fn)?;
                let sounds: Vec<LayerSound> = state
                    .selections
                    .iter()
                    .enumerate()
                    .map(|(li, s)| LayerSound {
                        layer: s.layer,
                        energy: s.answer_energy(),
                        spectrum: if s.spectrum.iter().flatten().any(|&v| v > 0.0) {
                            s.spectrum
                        } else {
                            building_sounds[li].spectrum
                        },
                    })
                    .collect();
                let mut groups: Vec<Group> = state
                    .selections
                    .iter()
                    .flat_map(|s| s.contributors.values())
                    .map(Contributor::group)
                    .collect();
                groups.sort_unstable_by_key(|g| g.key);
                let pl = place_loudness(
                    &groups,
                    &sounds,
                    (&building_curves, &building_layer_curves),
                    &flight_lines,
                    &passes_fn,
                    PILOT_RESOLUTION,
                )?;
                let mut layer_nden = [0.0; 6];
                for (layer, opt) in pl.layers {
                    if let Some(v) = opt {
                        layer_nden[layer as usize] = v;
                    }
                }
                let mut heard: Vec<&Contributor> = all_contributors(&state.selections)
                    .filter(|c| listed(c))
                    .collect();
                heard.sort_unstable_by_key(|c| c.group_key);
                let shares = row_shares(
                    &state.selections,
                    &heard,
                    (&lines, steady),
                    &building_curves,
                    Resolution::MAP.bin_db,
                );
                let nden = pl.place.nden_sone;
                let mut group_amount = BTreeMap::new();
                for (c, s) in heard.iter().zip(shares.listed) {
                    group_amount.insert(c.group_key, nden * s);
                }
                let keep = keep_rays[rx];
                let mut contributors = BTreeMap::new();
                for sel in state
                    .selections
                    .into_iter()
                    .filter(|s| s.layer != Layer::Aircraft)
                {
                    for (key, c) in sel.contributors {
                        contributors.insert(key, c);
                    }
                }
                let pilot = WallPilot {
                    total_nden: nden,
                    mean_sone: pl.place.mean_sone,
                    distributions: pl.distributions,
                    layer_nden,
                    group_amount,
                    contributors,
                    aircraft_amount: nden * shares.aircraft,
                    rest_amount: nden * shares.rest,
                    lden_energy,
                };
                Ok((pilot, keep.then_some(state.rays)))
            },
        )
        .collect::<Result<_, _>>()?;

    let (pilots, kept_rays): (Vec<WallPilot>, Vec<Option<PilotRays>>) = results.into_iter().unzip();
    Ok((pilots, kept_rays, building_layer_curves))
}

/// Spreads each active layer's unproved pilot deficit across walls proportionally to each wall's
/// own pilot ground energy (subtracting `flight_energy` for `Layer::Aircraft` so overhead flights
/// never steer airport ground deficit; falls back to uniform when pilot ground energy is zero).
fn spread_pilot_far_deficit(
    pilot_outputs: &mut [PilotWallOutput],
    wall_active: &[bool; 6],
    targets: &[[f64; PERIODS]; 6],
    weights: &[f64],
    flight_energy: &[[f64; PERIODS]],
) {
    let mut pilot_ground_means = [[0.0; PERIODS]; 6];
    let far_deficit: [[f64; PERIODS]; 6] = std::array::from_fn(|li| {
        if !wall_active[li] {
            return [0.0; PERIODS];
        }
        let is_aircraft = li == Layer::Aircraft as usize;
        let mut pilot_mean_total = [0.0; PERIODS];
        let mut pilot_mean_ground = [0.0; PERIODS];
        for (rx, &weight) in weights.iter().enumerate() {
            let e = pilot_outputs[rx].selections[li].answer_energy();
            for p in 0..PERIODS {
                pilot_mean_total[p] += weight * e[p];
                let ground = if is_aircraft {
                    (e[p] - flight_energy[rx][p]).max(0.0)
                } else {
                    e[p]
                };
                pilot_mean_ground[p] += weight * ground;
            }
        }
        pilot_ground_means[li] = pilot_mean_ground;
        std::array::from_fn(|p| (targets[li][p] - pilot_mean_total[p]).max(0.0))
    });
    for (rx, state) in pilot_outputs.iter_mut().enumerate() {
        for (li, sel) in state.selections.iter_mut().enumerate() {
            if !wall_active[li] {
                continue;
            }
            let is_aircraft = li == Layer::Aircraft as usize;
            let wall_e = sel.answer_energy();
            sel.estimate = std::array::from_fn(|p| {
                let mean_g = pilot_ground_means[li][p];
                if mean_g > 0.0 {
                    let wall_g = if is_aircraft {
                        (wall_e[p] - flight_energy[rx][p]).max(0.0)
                    } else {
                        wall_e[p]
                    };
                    far_deficit[li][p] * (wall_g / mean_g)
                } else {
                    far_deficit[li][p]
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An active aircraft layer's ground deficit must ignore overhead flight energy: with flights
    /// `[200, 0]`, zero proven ground, and sampled ground mean `10`, both equal walls get `10`
    /// (uniform), not `[20, 0]`; with proven ground `[2, 6]` and deficit `20`, they get `[10, 30]`.
    #[test]
    fn active_aircraft_pilot_deficit_ignores_overhead_flight_energy() {
        let make_state = |ac_energy: f64| {
            let mut selections: Vec<LayerSelection> =
                Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
            selections[Layer::Aircraft as usize].energy = [ac_energy, 0.0, 0.0];
            PilotWallOutput {
                selections,
                rays: Default::default(),
            }
        };
        let mut active = [false; 6];
        active[Layer::Aircraft as usize] = true;
        let weights = [0.5, 0.5];
        let flights = [[200.0, 0.0, 0.0], [0.0, 0.0, 0.0]];

        // Case 1: no proven ground -> uniform `[10, 10]` despite `[200, 0]` flights.
        let mut states = vec![make_state(200.0), make_state(0.0)];
        let mut targets = [[0.0; PERIODS]; 6];
        targets[Layer::Aircraft as usize] = [110.0, 0.0, 0.0];
        spread_pilot_far_deficit(&mut states, &active, &targets, &weights, &flights);
        assert!((states[0].selections[Layer::Aircraft as usize].estimate[0] - 10.0).abs() < 1e-12);
        assert!((states[1].selections[Layer::Aircraft as usize].estimate[0] - 10.0).abs() < 1e-12);

        // Case 2: proven ground `[2, 6]` + flights `[200, 0]` + ground deficit `20` -> `[10, 30]`.
        let mut states = vec![make_state(202.0), make_state(6.0)];
        targets[Layer::Aircraft as usize] = [124.0, 0.0, 0.0];
        spread_pilot_far_deficit(&mut states, &active, &targets, &weights, &flights);
        assert!((states[0].selections[Layer::Aircraft as usize].estimate[0] - 10.0).abs() < 1e-12);
        assert!((states[1].selections[Layer::Aircraft as usize].estimate[0] - 30.0).abs() < 1e-12);
    }
}
