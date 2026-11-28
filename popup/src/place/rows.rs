//! Contributor merging across receivers, standalone per-row sone scoring, map polyline attachment
//! and opened-row loudest-wall segment listing for a place.

use crate::candidates::{Attributes, Candidate, DisplayRef, GROUND_REACH_M};
use crate::evaluate::Receiver;
use crate::lines::whole_lines;
use crate::listing::{Arrival, EvaluatedPiece, list_source};
use crate::loudness::loudness;
use crate::percentiles::{Line, Passes, Resolution, distributions_of, passes_at};
use crate::place::Place;
use crate::place::pilot::WallFinal;
use crate::place::select::PlaceLayer;
use crate::release::RingFiles;
use crate::rows::Row;
use crate::selection::{LayerSelection, loudest_pieces};
use crate::update::Contributor;
use physics::bands::{PERIODS, lden_energy};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use tiles::sources::Layer;

/// Per-group building-mean energy override paired with completed walls for metadata merging.
pub(crate) type ContributorOverride<'a> = (&'a HashMap<u64, [f64; PERIODS]>, &'a [WallFinal]);

/// Merges per-receiver contributors into place-level contributors in deterministic key order.
pub(crate) fn merge_contributors(
    layers: &[PlaceLayer],
    place: &Place,
    shares: Option<&HashMap<u64, f64>>,
    override_data: Option<ContributorOverride<'_>>,
) -> Vec<Contributor> {
    let mut by_key: BTreeMap<u64, Contributor> = BTreeMap::new();
    let mut offer = |key: u64, c: &Contributor, alpha: f64, add_energy: bool| {
        let entry = by_key.entry(key).or_insert_with(|| Contributor {
            group_key: c.group_key,
            layer: c.layer,
            energy: [0.0; PERIODS],
            weather: Default::default(),
            distance_m: c.distance_m,
            slant_distance_m: c.slant_distance_m,
            display: c.display,
            display_lden: f64::NEG_INFINITY,
            pieces: Vec::new(),
            lines: Vec::new(),
            heard: None,
            nden_sone: None,
            share: shares.map(|m| m.get(&key).copied().unwrap_or(0.0)),
            path: Default::default(),
        });
        if add_energy {
            for (tot, &val) in entry.energy.iter_mut().zip(&c.energy) {
                *tot += alpha * val;
            }
        }
        entry.distance_m = entry.distance_m.min(c.distance_m);
        entry.slant_distance_m = entry.slant_distance_m.min(c.slant_distance_m);
        let order = |d: DisplayRef| (d.ring, d.tile, d.attribute);
        if c.display_lden > entry.display_lden
            || (c.display_lden == entry.display_lden && order(c.display) < order(entry.display))
        {
            entry.display = c.display;
            entry.display_lden = c.display_lden;
        }
        if shares.is_none() {
            entry.pieces.extend(c.pieces.iter().copied());
            if entry.pieces.len() >= 2 * crate::update::CONTRIBUTOR_PIECES {
                loudest_pieces(&mut entry.pieces);
            }
        }
    };
    let use_override = override_data.is_some();
    for layer in layers.iter().filter(|l| l.layer != Layer::Aircraft) {
        for (rx, sel) in layer.receivers.iter().enumerate() {
            let alpha = place.receivers[rx].weight;
            for (&key, c) in &sel.contributors {
                offer(key, c, alpha, !use_override);
            }
        }
    }
    if let Some((energy_map, complete_walls)) = override_data {
        for wf in complete_walls {
            for (&key, c) in &wf.contributors {
                offer(key, c, 0.0, false);
            }
        }
        for (key, c) in &mut by_key {
            if let Some(&e) = energy_map.get(key) {
                c.energy = e;
            }
        }
    }
    by_key.into_values().collect()
}

/// Computes standalone per-row and per-part loudness in sone weighted across `walls`.
pub(crate) fn score_building_rows(
    rows: &mut [Row],
    displays: &HashMap<u64, serde_json::Value>,
    walls: &[WallFinal],
    wall_weights: &HashMap<usize, f64>,
    resolution: Resolution,
) {
    rows.par_iter_mut().for_each(|row| {
        for part in &mut row.parts {
            let display = &displays[&part.group_key];
            part.heard = passes_at(part, display);
            let mut sum_sone = 0.0;
            for wf in walls {
                let Some(c) = wf.contributors.get(&part.group_key) else {
                    continue;
                };
                let curves = wf
                    .layer_curves
                    .iter()
                    .find(|(l, _)| *l == part.layer)
                    .map(|(_, c)| c)
                    .expect("layer curve");
                let line = Line::of(&c.group(), &Passes::read(part.layer, display));
                let dist = match &line {
                    Some(line) => {
                        distributions_of(std::slice::from_ref(line), [0.0; PERIODS], resolution)
                    }
                    None => distributions_of(&[], c.energy, resolution),
                };
                let alone = loudness(&dist, curves).nden_sone;
                let w = wall_weights.get(&wf.rx).copied().unwrap_or(0.0);
                sum_sone += w * alone;
            }
            part.nden_sone = Some(sum_sone);
        }
        row.nden_sone = if row.parts.len() == 1 {
            row.parts[0].nden_sone
        } else {
            let mut sum_sone = 0.0;
            for wf in walls {
                let mut lines = Vec::new();
                let mut steady = [0.0; PERIODS];
                let mut loudest_layer: Option<(f64, Layer)> = None;
                for part in &row.parts {
                    let Some(c) = wf.contributors.get(&part.group_key) else {
                        continue;
                    };
                    let display = &displays[&part.group_key];
                    let line = Line::of(&c.group(), &Passes::read(part.layer, display));
                    let e_lden = lden_energy(&c.energy);
                    if loudest_layer.is_none_or(|(best, _)| e_lden > best) {
                        loudest_layer = Some((e_lden, part.layer));
                    }
                    match line {
                        Some(line) => lines.push(line),
                        None => {
                            for (s, &v) in steady.iter_mut().zip(&c.energy) {
                                *s += v;
                            }
                        }
                    }
                }
                if let Some((_, layer)) = loudest_layer {
                    let curves = wf
                        .layer_curves
                        .iter()
                        .find(|(l, _)| *l == layer)
                        .map(|(_, c)| c)
                        .expect("layer curve");
                    let dist = distributions_of(&lines, steady, resolution);
                    let w = wall_weights.get(&wf.rx).copied().unwrap_or(0.0);
                    sum_sone += w * loudness(&dist, curves).nden_sone;
                }
            }
            Some(sum_sone)
        };
    });
}

/// Attaches map polylines to `rows` for the final update.
pub(crate) fn attach_row_lines(
    rows: &mut [Row],
    rings: &[OnceLock<RingFiles>],
    place: &Place,
    obstacles: &crate::obstacles::Scene<'_>,
) -> Result<(), String> {
    let keys: Vec<u64> = rows
        .iter()
        .flat_map(|row| row.parts.iter().map(|part| part.group_key))
        .collect();
    if keys.is_empty() {
        return Ok(());
    }
    let read: Vec<&RingFiles> = rings.iter().filter_map(OnceLock::get).collect();
    let building = place.building.as_ref().map(|b| (&b.footprint, obstacles));
    let lines = whole_lines(
        &read,
        &place.frame,
        &keys,
        if place.is_single() {
            place.receivers[0].position
        } else {
            [0.0, 0.0]
        },
        GROUND_REACH_M + place.receiver_radius_m(),
        building,
    )?;
    let parts = rows.iter_mut().flat_map(|row| row.parts.iter_mut());
    for (part, lines) in parts.zip(lines) {
        part.lines = lines;
    }
    Ok(())
}

/// Evaluates opened-row segments and arrival ray at the single wall where the asked source is loudest.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_opened_source(
    layers: &mut [PlaceLayer],
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    kept_source_candidates: &[Candidate],
    source_keys: &[u64],
    piece: Option<usize>,
    attributes: &Attributes,
) -> Result<(Vec<EvaluatedPiece>, Option<Arrival>), String> {
    if source_keys.is_empty() {
        return Ok((Vec::new(), None));
    }
    if place.is_single() {
        let mut single: Vec<LayerSelection> = layers
            .iter_mut()
            .map(|l| std::mem::replace(&mut l.receivers[0], LayerSelection::new(l.layer)))
            .collect();
        let res = list_source(&mut single, &receivers[0], attributes, piece);
        for (layer, sel) in layers.iter_mut().zip(single) {
            layer.receivers[0] = sel;
        }
        let (pieces, arrival) = res?;
        return Ok((pieces, Some(arrival)));
    }
    let best_rx = (0..place.receivers.len())
        .max_by(|&a, &b| {
            let sum_lden = |rx: usize| -> f64 {
                let mut e = [0.0; PERIODS];
                for layer in layers.iter() {
                    for &key in source_keys {
                        if let Some(c) = layer.receivers[rx].contributors.get(&key) {
                            for (tot, &val) in e.iter_mut().zip(&c.energy) {
                                *tot += val;
                            }
                        }
                    }
                }
                lden_energy(&e)
            };
            sum_lden(a).total_cmp(&sum_lden(b)).then(b.cmp(&a))
        })
        .unwrap_or(0);
    let mut single: Vec<LayerSelection> =
        Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
    for c in kept_source_candidates {
        let d = c.distance_from(place.receivers[best_rx].position);
        if d <= GROUND_REACH_M {
            let mut local = c.clone();
            local.distance_m = d;
            single[local.layer as usize].pending.push(local);
        }
    }
    for sel in &mut single {
        let asked = std::mem::take(&mut sel.pending);
        if !asked.is_empty() {
            sel.evaluate_kept(asked, &receivers[best_rx], attributes)?;
        }
    }
    let (pieces, mut arrival) = list_source(&mut single, &receivers[best_rx], attributes, piece)?;
    arrival.facade = place.receivers[best_rx].facade;
    Ok((pieces, Some(arrival)))
}
