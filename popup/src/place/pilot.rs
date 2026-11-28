//! Complete-wall loudness and share evaluation (`Resolution::CLICK`) plus the MAP-resolution
//! pilot computed across all `M` walls for stratified paired-difference estimation.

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
use crate::place::walls::{PilotWallState, PreparedRetained, pilot_wall_selections};
use crate::selection::LayerSelection;
use crate::shares::{row_shares, row_shares_at_bin_db};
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
    pub group_energies: BTreeMap<u64, [f64; PERIODS]>,
    pub contributors: BTreeMap<u64, Contributor>,
    pub aircraft_share: f64,
    pub rest_share: f64,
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
    pub energy_override: Option<HashMap<u64, [f64; PERIODS]>>,
}

/// MAP-resolution loudness, distribution and share pilot computed at every wall `0..M-1`.
pub(crate) struct WallPilot {
    pub total_nden: f64,
    pub mean_sone: [f64; PERIODS],
    pub distributions: [Distribution; PERIODS],
    pub layer_nden: [f64; 6],
    pub group_amount: BTreeMap<u64, f64>,
    pub group_energy: BTreeMap<u64, [f64; PERIODS]>,
    pub contributors: BTreeMap<u64, Contributor>,
    pub aircraft_amount: f64,
    pub rest_amount: f64,
}

pub(crate) fn finish_wall(
    rx: usize,
    selections: &[LayerSelection],
    flight_energy: [f64; PERIODS],
    flight_passes: &FlightPasses,
    flight_spec_db: [f64; 24],
    cache: &DisplayCache<'_>,
) -> Result<WallFinal, String> {
    let flight_lines = Line::flight_passes(flight_passes);
    let passes_fn = |g: &Group| cache.passes(g);
    let (lines, steady) = click_lines(selections, &flight_lines, &passes_fn)?;
    let flight_sound = FlightSound {
        energy: flight_energy,
        spectrum_db: Some(flight_spec_db),
    };
    let sounds = layer_sounds(selections);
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
    let mut heard: Vec<&Contributor> = all_contributors(selections).filter(|c| listed(c)).collect();
    heard.sort_unstable_by_key(|c| c.group_key);
    let shares = row_shares(selections, &heard, (&lines, steady), &place_curves);
    let mut group_shares = BTreeMap::new();
    for (c, s) in heard.iter().zip(shares.listed) {
        group_shares.insert(c.group_key, s);
    }
    let mut group_energies = BTreeMap::new();
    let mut contributors = BTreeMap::new();
    for sel in selections.iter().filter(|s| s.layer != Layer::Aircraft) {
        for (&key, c) in &sel.contributors {
            group_energies.insert(key, c.energy);
            contributors.insert(key, c.clone());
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
        group_energies,
        contributors,
        aircraft_share: shares.aircraft,
        rest_share: shares.rest,
    })
}

/// Outputs of `build_wall_pilots`: per-wall pilots, resumable states for the walls of Round 1's
/// picks, and the building-level per-layer loudness curves shared across pilot evaluations.
pub(crate) type BuiltPilots = (
    Vec<WallPilot>,
    Vec<Option<PilotWallState>>,
    Vec<(Layer, [crate::loudness::Curve; PERIODS])>,
);

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_wall_pilots(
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
    keep_states: &[bool],
) -> Result<BuiltPilots, String> {
    let wall_count = place.receivers.len();
    let mut pilot_states: Vec<PilotWallState> = (0..wall_count)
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
                keep_states[rx],
            )
        })
        .collect::<Result<_, _>>()?;

    let building_sounds: Vec<LayerSound> = layers
        .iter()
        .map(|layer| {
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
                energy: layer.mean_energy(place),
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

    let mut pilot_means = [[0.0; PERIODS]; 6];
    let far_deficit: [[f64; PERIODS]; 6] = std::array::from_fn(|li| {
        if !wall_active[li] {
            return [0.0; PERIODS];
        }
        let target = layers[li].mean_energy(place);
        let mut pilot_mean = [0.0; PERIODS];
        for (rx, r) in place.receivers.iter().enumerate() {
            let e = pilot_states[rx].selections[li].answer_energy();
            for p in 0..PERIODS {
                pilot_mean[p] += r.weight * e[p];
            }
        }
        pilot_means[li] = pilot_mean;
        std::array::from_fn(|p| (target[p] - pilot_mean[p]).max(0.0))
    });
    for state in &mut pilot_states {
        for (li, sel) in state.selections.iter_mut().enumerate() {
            if wall_active[li] {
                let wall_e = sel.answer_energy();
                sel.estimate = std::array::from_fn(|p| {
                    if pilot_means[li][p] > 0.0 {
                        far_deficit[li][p] * (wall_e[p] / pilot_means[li][p])
                    } else {
                        far_deficit[li][p]
                    }
                });
            }
        }
    }

    let pilots: Vec<WallPilot> = pilot_states
        .par_iter()
        .enumerate()
        .map(|(rx, state)| -> Result<WallPilot, String> {
            let selections = &state.selections;
            let flight_lines = Line::flight_passes(&flight_passes[rx]);
            let passes_fn = |g: &Group| cache.passes(g);
            let (lines, steady) = click_lines(selections, &flight_lines, &passes_fn)?;
            let sounds: Vec<LayerSound> = selections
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
            let mut groups: Vec<Group> = selections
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
                Resolution::MAP,
            )?;
            let mut layer_nden = [0.0; 6];
            for (layer, opt) in pl.layers {
                if let Some(v) = opt {
                    layer_nden[layer as usize] = v;
                }
            }
            let mut heard: Vec<&Contributor> =
                all_contributors(selections).filter(|c| listed(c)).collect();
            heard.sort_unstable_by_key(|c| c.group_key);
            let shares = row_shares_at_bin_db(
                selections,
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
            let mut group_energy = BTreeMap::new();
            let mut contributors = BTreeMap::new();
            for sel in selections.iter().filter(|s| s.layer != Layer::Aircraft) {
                for (&key, c) in &sel.contributors {
                    group_energy.insert(key, c.energy);
                    contributors.insert(key, c.clone());
                }
            }
            Ok(WallPilot {
                total_nden: nden,
                mean_sone: pl.place.mean_sone,
                distributions: pl.distributions,
                layer_nden,
                group_amount,
                group_energy,
                contributors,
                aircraft_amount: nden * shares.aircraft,
                rest_amount: nden * shares.rest,
            })
        })
        .collect::<Result<_, _>>()?;

    let kept_states: Vec<Option<PilotWallState>> = pilot_states
        .into_iter()
        .enumerate()
        .map(|(rx, mut state)| {
            if !keep_states[rx] {
                return None;
            }
            for (li, sel) in state.selections.iter_mut().enumerate() {
                if wall_active[li] {
                    sel.estimate = [0.0; PERIODS];
                }
            }
            Some(state)
        })
        .collect();
    Ok((pilots, kept_states, building_layer_curves))
}
