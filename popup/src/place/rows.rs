//! Contributor merging across receivers, standalone per-row sone scoring, map polyline attachment
//! and opened-row loudest-wall segment listing for a place.

use crate::candidates::{Attributes, Candidate, DisplayRef, GROUND_REACH_M};
use crate::evaluate::{Receiver, Scratch, period_sums};
use crate::lines::whole_lines;
use crate::listing::{Arrival, EvaluatedPiece, list_source};
use crate::loudness::{loudness, own_nden};
use crate::percentiles::{Line, Passes, Resolution, distributions_of, passes_at};
use crate::place::Place;
use crate::place::pilot::WallFinal;
use crate::place::select::{PAIR_BATCH, PlaceLayer, eval_pair};
use crate::release::RingFiles;
use crate::rows::Row;
use crate::selection::{LayerSelection, loudest_pieces};
use crate::update::Contributor;
use physics::bands::{PERIODS, lden_energy};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use tiles::sources::Layer;

/// Per-group building-mean energy override paired with completed walls and pilot contributors for
/// metadata merging so pilot-only sources are never dropped from rows or share accounting.
pub(crate) type ContributorOverride<'a> = (
    &'a HashMap<u64, [f64; PERIODS]>,
    &'a [WallFinal],
    &'a [Contributor],
);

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
    if let Some((energy_map, complete_walls, pilot_contributors)) = override_data {
        for wall in complete_walls {
            for (&key, contributor) in &wall.contributors {
                offer(key, contributor, 0.0, false);
            }
        }
        for contributor in pilot_contributors {
            offer(contributor.group_key, contributor, 0.0, false);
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
/// Single parts use `own_nden` directly (matching the single-point click path and exact reference).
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
            let passes = Passes::read(part.layer, display);
            let mut sum_sone = 0.0;
            let mut matched_wall = false;
            for wall in walls {
                let Some(contributor) = wall.contributors.get(&part.group_key) else {
                    continue;
                };
                matched_wall = true;
                let curves = wall
                    .layer_curves
                    .iter()
                    .find(|(layer, _)| *layer == part.layer)
                    .map(|(_, curves)| curves)
                    .expect("layer curve");
                let line = Line::of(&contributor.group(), &passes);
                let alone = match &line {
                    Some(line) => own_nden(Some(line), [0.0; PERIODS], curves),
                    None => own_nden(None, contributor.energy, curves),
                };
                let weight = wall_weights.get(&wall.rx).copied().unwrap_or(0.0);
                sum_sone += weight * alone;
            }
            if !matched_wall
                && let Some(first_wall) = walls.first()
                && let Some((_, curves)) = first_wall
                    .layer_curves
                    .iter()
                    .find(|(layer, _)| *layer == part.layer)
            {
                let line = Line::of(&part.group(), &passes);
                sum_sone = match &line {
                    Some(line) => own_nden(Some(line), [0.0; PERIODS], curves),
                    None => own_nden(None, part.energy, curves),
                };
            }
            part.nden_sone = Some(sum_sone);
        }
        row.nden_sone = if row.parts.len() == 1 {
            row.parts[0].nden_sone
        } else {
            let mut sum_sone = 0.0;
            for wall in walls {
                let mut lines = Vec::new();
                let mut steady = [0.0; PERIODS];
                let mut loudest_layer: Option<(f64, Layer)> = None;
                for part in &row.parts {
                    let Some(contributor) = wall.contributors.get(&part.group_key) else {
                        continue;
                    };
                    let display = &displays[&part.group_key];
                    let line = Line::of(&contributor.group(), &Passes::read(part.layer, display));
                    let energy_lden = lden_energy(&contributor.energy);
                    if loudest_layer.is_none_or(|(best, _)| energy_lden > best) {
                        loudest_layer = Some((energy_lden, part.layer));
                    }
                    match line {
                        Some(line) => lines.push(line),
                        None => {
                            for (sum, &val) in steady.iter_mut().zip(&contributor.energy) {
                                *sum += val;
                            }
                        }
                    }
                }
                if let Some((_, layer)) = loudest_layer {
                    let curves = wall
                        .layer_curves
                        .iter()
                        .find(|(l, _)| *l == layer)
                        .map(|(_, curves)| curves)
                        .expect("layer curve");
                    let dist = distributions_of(&lines, steady, resolution);
                    let weight = wall_weights.get(&wall.rx).copied().unwrap_or(0.0);
                    sum_sone += weight * loudness(&dist, curves).nden_sone;
                }
            }
            Some(sum_sone)
        };
    });
}

/// Attaches map polylines to `rows` for the final update.
pub(crate) fn attach_row_lines(
    rows: &mut [Row],
    read: &[&RingFiles],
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
    let building = place.building.as_ref().map(|b| (&b.footprint, obstacles));
    let lines = whole_lines(
        read,
        &place.frame,
        &keys,
        if place.is_outdoor() {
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
    if place.is_outdoor() {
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
    // Evaluate the opened source's pieces across all exposed walls in bounded batches to find
    // the single wall where it is loudest, without altering the building's main selection state.
    let wall_count = place.receivers.len();
    let mut wall_energy = vec![[0.0; PERIODS]; wall_count];
    if !kept_source_candidates.is_empty() {
        let mut pair_batch: Vec<(usize, usize)> = Vec::with_capacity(PAIR_BATCH);
        let flush_batch =
            |batch: &[(usize, usize)], energies: &mut [[f64; PERIODS]]| -> Result<(), String> {
                let evals: Vec<Result<Option<[f64; PERIODS]>, String>> = batch
                    .par_iter()
                    .map_init(Scratch::default, |scratch, &(rx, ci)| {
                        Ok(eval_pair(
                            &receivers[rx],
                            &kept_source_candidates[ci],
                            attributes,
                            scratch,
                        )?
                        .map(|(_, received)| period_sums(&received.bands)))
                    })
                    .collect();
                for (&(rx, _), result) in batch.iter().zip(evals) {
                    if let Some(received) = result? {
                        for (sum, val) in energies[rx].iter_mut().zip(received) {
                            *sum += val;
                        }
                    }
                }
                Ok(())
            };
        for rx in 0..wall_count {
            for ci in 0..kept_source_candidates.len() {
                pair_batch.push((rx, ci));
                if pair_batch.len() >= PAIR_BATCH {
                    flush_batch(&pair_batch, &mut wall_energy)?;
                    pair_batch.clear();
                }
            }
        }
        if !pair_batch.is_empty() {
            flush_batch(&pair_batch, &mut wall_energy)?;
        }
    }
    let best_rx = (0..wall_count)
        .max_by(|&a, &b| {
            lden_energy(&wall_energy[a])
                .total_cmp(&lden_energy(&wall_energy[b]))
                .then(b.cmp(&a))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::distribution::Distribution;
    use crate::loudness::{LayerSound, Loudness, NO_FLIGHTS, curves};
    use crate::percentiles::tests::contributor;
    use physics::bands::{BANDS, energy};
    use serde_json::json;

    /// Defect 9: single-part building rows must use `own_nden` directly (matching exact reference
    /// and single-point clicks) instead of a binned distribution.
    #[test]
    fn exact_single_part_alone_sone_matches_own_nden() {
        let shape: [f64; BANDS] = [0.002, 0.03, 0.09, 0.28, 0.42, 0.18, 0.03, 0.004];
        let layer_sound = LayerSound {
            layer: Layer::Road,
            energy: [energy(60.0); PERIODS],
            spectrum: [shape; PERIODS],
        };
        let road_curves = curves(&[layer_sound], &NO_FLIGHTS);
        // Intermittent road (few vehicles/h at 10 m) where binned distributions diverge from own_nden.
        let part = contributor(7, Layer::Road, 58.0, 10.0);
        let display = json!({"name": "Quiet Lane", "speed_kmh": 50.0, "aadt_light": 40.0});
        let passes = Passes::read(Layer::Road, &display);
        let line = Line::of(&part.group(), &passes).expect("intermittent road has a moving line");
        let expected = own_nden(Some(&line), [0.0; PERIODS], &road_curves);

        let wall = WallFinal {
            rx: 0,
            loudness: Loudness {
                mean_sone: [1.0; PERIODS],
                nden_sone: 1.0,
            },
            distributions: std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db)),
            layer_ndens: [None; 6],
            layer_curves: vec![(Layer::Road, road_curves)],
            group_shares: BTreeMap::new(),
            group_energies: BTreeMap::new(),
            contributors: BTreeMap::from([(7, part.clone())]),
            aircraft_share: 0.0,
            rest_share: 0.0,
        };
        let mut rows = vec![Row::of(part)];
        let displays = HashMap::from([(7, display)]);
        let weights = HashMap::from([(0, 1.0)]);
        score_building_rows(&mut rows, &displays, &[wall], &weights, Resolution::CLICK);
        let got = rows[0].nden_sone.unwrap();
        assert!(
            (got - expected).abs() < 1e-12,
            "single-part alone sone must equal own_nden ({expected}), got {got}"
        );
    }
}
