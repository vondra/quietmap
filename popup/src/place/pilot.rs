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
use crate::place::walls::{PreparedRetained, pilot_wall_selections};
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
    pub group_shares: HashMap<u64, f64>,
    pub aircraft_share: f64,
    pub rest_share_base: f64,
    pub complete_walls: Vec<WallFinal>,
    pub wall_weights: HashMap<usize, f64>,
    pub energy_override: Option<HashMap<u64, [f64; PERIODS]>>,
}

/// MAP-resolution loudness and share pilot computed at every wall `0..M-1`.
pub(crate) struct WallPilot {
    pub total_nden: f64,
    pub mean_sone: [f64; PERIODS],
    pub layer_nden: [f64; 6],
    pub group_amount: BTreeMap<u64, f64>,
    pub group_energy: BTreeMap<u64, [f64; PERIODS]>,
    pub aircraft_amount: f64,
    pub rest_amount: f64,
}

pub(crate) fn finish_wall_from_sels(
    rx: usize,
    sels: &[LayerSelection],
    flight_energy: [f64; PERIODS],
    flight_passes: &FlightPasses,
    flight_spec_db: [f64; 24],
    cache: &DisplayCache<'_>,
) -> Result<WallFinal, String> {
    let flight_lines = Line::flight_passes(flight_passes);
    let passes_fn = |g: &Group| cache.passes(g);
    let (lines, steady) = click_lines(sels, &flight_lines, &passes_fn)?;
    let flight_sound = FlightSound {
        energy: flight_energy,
        spectrum_db: Some(flight_spec_db),
    };
    let sounds = layer_sounds(sels);
    let place_curves = curves(&sounds, &flight_sound);
    let own_layer_curves = layer_curves(&sounds, &flight_sound);
    let mut groups: Vec<Group> = sels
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
    let mut heard: Vec<&Contributor> = all_contributors(sels).filter(|c| listed(c)).collect();
    heard.sort_unstable_by_key(|c| c.group_key);
    let shares = row_shares(sels, &heard, (&lines, steady), &place_curves);
    let mut group_shares = BTreeMap::new();
    for (c, s) in heard.iter().zip(shares.listed) {
        group_shares.insert(c.group_key, s);
    }
    let mut group_energies = BTreeMap::new();
    let mut contributors = BTreeMap::new();
    for s in sels.iter().filter(|s| s.layer != Layer::Aircraft) {
        for (&key, c) in &s.contributors {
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
) -> Result<Vec<WallPilot>, String> {
    let m = place.receivers.len();
    let mut local_sels: Vec<Vec<LayerSelection>> = (0..m)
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
                attributes,
            )
        })
        .collect::<Result<_, _>>()?;

    let bldg_sounds: Vec<LayerSound> = layers
        .iter()
        .map(|l| {
            let mut spec = l.mean_spectrum;
            for (rx, sel) in l.receivers.iter().enumerate() {
                let w = place.receivers[rx].weight;
                for (dst, src) in spec.iter_mut().zip(sel.spectrum) {
                    for (s, v) in dst.iter_mut().zip(src) {
                        *s += w * v;
                    }
                }
            }
            LayerSound {
                layer: l.layer,
                energy: l.mean_energy(place),
                spectrum: spec,
            }
        })
        .collect();
    let mean_fl_e: [f64; PERIODS] = std::array::from_fn(|p| {
        place
            .receivers
            .iter()
            .enumerate()
            .map(|(rx, r)| r.weight * flight_energy[rx][p])
            .sum()
    });
    let bldg_fl = FlightSound {
        energy: mean_fl_e,
        spectrum_db: Some(flight_spec_db),
    };
    let bldg_curves = curves(&bldg_sounds, &bldg_fl);
    let bldg_layer_curves = layer_curves(&bldg_sounds, &bldg_fl);

    let far_floor: [[f64; PERIODS]; 6] = std::array::from_fn(|li| {
        if li == Layer::Aircraft as usize || !wall_active[li] {
            return [0.0; PERIODS];
        }
        let target = layers[li].mean_energy(place);
        let mut pilot_mean = [0.0; PERIODS];
        for (rx, r) in place.receivers.iter().enumerate() {
            let e = local_sels[rx][li].answer_energy();
            for p in 0..PERIODS {
                pilot_mean[p] += r.weight * e[p];
            }
        }
        std::array::from_fn(|p| (target[p] - pilot_mean[p]).max(0.0))
    });
    for (rx, sels) in local_sels.iter_mut().enumerate() {
        for (li, sel) in sels.iter_mut().enumerate() {
            if li == Layer::Aircraft as usize {
                sel.energy = flight_energy[rx];
            } else if wall_active[li] {
                sel.estimate = far_floor[li];
            }
        }
    }

    local_sels
        .into_par_iter()
        .enumerate()
        .map(|(rx, sels)| -> Result<WallPilot, String> {
            let flight_lines = Line::flight_passes(&flight_passes[rx]);
            let passes_fn = |g: &Group| cache.passes(g);
            let (lines, steady) = click_lines(&sels, &flight_lines, &passes_fn)?;
            let sounds: Vec<LayerSound> = sels
                .iter()
                .enumerate()
                .map(|(li, s)| LayerSound {
                    layer: s.layer,
                    energy: s.answer_energy(),
                    spectrum: if s.spectrum.iter().flatten().any(|&v| v > 0.0) {
                        s.spectrum
                    } else {
                        bldg_sounds[li].spectrum
                    },
                })
                .collect();
            let mut groups: Vec<Group> = sels
                .iter()
                .flat_map(|s| s.contributors.values())
                .map(Contributor::group)
                .collect();
            groups.sort_unstable_by_key(|g| g.key);
            let pl = place_loudness(
                &groups,
                &sounds,
                (&bldg_curves, &bldg_layer_curves),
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
                all_contributors(&sels).filter(|c| listed(c)).collect();
            heard.sort_unstable_by_key(|c| c.group_key);
            let shares = row_shares_at_bin_db(
                &sels,
                &heard,
                (&lines, steady),
                &bldg_curves,
                Resolution::MAP.bin_db,
            );
            let nden = pl.place.nden_sone;
            let mut group_amount = BTreeMap::new();
            for (c, s) in heard.iter().zip(shares.listed) {
                group_amount.insert(c.group_key, nden * s);
            }
            let mut group_energy = BTreeMap::new();
            for sel in sels.iter().filter(|s| s.layer != Layer::Aircraft) {
                for (&key, c) in &sel.contributors {
                    group_energy.insert(key, c.energy);
                }
            }
            Ok(WallPilot {
                total_nden: nden,
                mean_sone: pl.place.mean_sone,
                layer_nden,
                group_amount,
                group_energy,
                aircraft_amount: nden * shares.aircraft,
                rest_amount: nden * shares.rest,
            })
        })
        .collect()
}
