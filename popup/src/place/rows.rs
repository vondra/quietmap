//! Contributor merging across receivers, map polyline attachment using cached parsed source tiles
//! and opened-row loudest-wall segment listing for a place.

use crate::candidates::{Attributes, Candidate, DisplayRef, GROUND_REACH_M};
use crate::evaluate::{Receiver, Scratch, period_sums};
use crate::lines::whole_lines;
use crate::listing::{Arrival, EvaluatedPiece, list_source};
use crate::place::Place;
use crate::place::io::DisplayCache;
use crate::place::pilot::WallFinal;
use crate::place::select::{PAIR_BATCH, PlaceLayer, eval_pair};
use crate::rows::Row;
use crate::selection::{LayerSelection, loudest_pieces};
use crate::update::Contributor;
use physics::bands::{PERIOD_HOURS, PERIODS, lden_energy};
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
    shares: Option<&BTreeMap<u64, f64>>,
    override_data: Option<ContributorOverride<'_>>,
) -> Vec<Contributor> {
    let mut by_key: BTreeMap<u64, Contributor> = BTreeMap::new();
    let mut offer = |key: u64, c: &Contributor, alpha: f64, add_energy: bool| {
        let entry = by_key.entry(key).or_insert_with(|| Contributor {
            group_key: c.group_key,
            layer: c.layer,
            energy: [0.0; PERIODS],
            band_hours: [0.0; physics::bands::BANDS],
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
        // The bands keep the receivers' mean spectrum whoever tells the energy; a contributor only a
        // wall or the pilot heard (weight 0) lends its spectrum where no receiver has one.
        let unheard = entry.band_hours.iter().all(|&hours| hours == 0.0);
        let weight = if alpha == 0.0 && unheard { 1.0 } else { alpha };
        for (tot, &val) in entry.band_hours.iter_mut().zip(&c.band_hours) {
            *tot += weight * val;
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
                // The bands follow the energy that replaced the receivers': the same spectrum at
                // the building's level.
                let hours: f64 = (0..PERIODS).map(|p| e[p] * PERIOD_HOURS[p]).sum();
                let heard: f64 = c.band_hours.iter().sum();
                if heard > 0.0 {
                    c.band_hours = c.band_hours.map(|band| band * hours / heard);
                }
            }
        }
    }
    by_key.into_values().collect()
}

/// Attaches map polylines to `rows` for the final update using already-parsed source tiles held by
/// `cache` (avoiding re-parsing every sources tile header).
pub(crate) fn attach_row_lines(
    rows: &mut [Row],
    cache: &DisplayCache<'_>,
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
    let parsed_tiles = cache.parsed_tiles();
    let lines = whole_lines(
        &parsed_tiles,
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
    if kept_source_candidates.is_empty() {
        return Ok((Vec::new(), Some(Arrival::default())));
    }
    // Evaluate the opened source's pieces across all exposed walls in bounded batches to find
    // the single wall where it is loudest, without altering the building's main selection state.
    let wall_count = place.receivers.len();
    let mut wall_energy = vec![[0.0; PERIODS]; wall_count];
    {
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
    if arrival.pieces > 0 {
        arrival.facade = place.receivers[best_rx].facade;
    }
    Ok((pieces, Some(arrival)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::{BuildingClick, Facade};
    use crate::obstacles::{Footprint, Scene};
    use crate::place::{BuildingPlace, PlaceReceiver};
    use crate::scene::Ground;
    use physics::bands::BANDS;
    use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
    use tiles::geo::{LocalFrame, TileId};
    use tiles::obstacles::EnvelopeClass;

    /// A building of two façade receivers of equal weight, 10 m apart.
    fn two_facade_place(frame: LocalFrame, tile: TileId, weather: PlaceWeather) -> Place {
        let facade = |index: usize, x: f64| Facade {
            position: [x, 0.0],
            outward_bearing_deg: 0.0,
            index,
            altitude_m: 4.0,
            reflection_db: 0.0,
        };
        Place {
            frame,
            centre: tile,
            anchor: tile.centre(),
            anchor_lat: tile.centre().to_degrees().0,
            anchor_lon: tile.centre().to_degrees().1,
            weather,
            receivers: vec![
                PlaceReceiver {
                    position: [0.0, 0.0],
                    altitude_m: 4.0,
                    reflection_db: 0.0,
                    weight: 0.5,
                    facade: Some(facade(0, 0.0)),
                },
                PlaceReceiver {
                    position: [10.0, 0.0],
                    altitude_m: 4.0,
                    reflection_db: 0.0,
                    weight: 0.5,
                    facade: Some(facade(1, 10.0)),
                },
            ],
            rx_low: [0.0, 0.0],
            rx_high: [10.0, 0.0],
            building: Some(BuildingPlace {
                click: BuildingClick {
                    footprint_id: 42,
                    height_m: 8.0,
                    receivers: 2,
                },
                footprint: Footprint {
                    id: 42,
                    height_m: 8.0,
                    envelope: EnvelopeClass::Residential,
                    rings: Vec::new(),
                },
                exterior_seed: 1,
            }),
        }
    }

    /// A building's final answer takes each source's energy from the building's own estimate; the
    /// source's bands follow it, so a range's shot is told on a building as it is outdoors: the
    /// receivers' mean spectrum at the building's level, a wall's alone where no receiver heard it.
    #[test]
    fn a_building_answer_keeps_the_bands_at_the_overriding_energy() {
        let tile = TileId { x: 2212, y: 1387 };
        let weather = PlaceWeather {
            favourable: FavourableProbability {
                by_sector: [[0.5; SECTORS]; PERIODS],
            },
            alpha_db_per_km: [0.0; BANDS],
        };
        let place = two_facade_place(LocalFrame::at(tile.centre()), tile, weather);
        let heard = |key: u64, low: f64, high: f64| {
            let mut c = crate::percentiles::tests::contributor(key, Layer::Industry, 40.0, 100.0);
            (c.band_hours[0], c.band_hours[4]) = (low, high);
            c
        };
        let mut layers: Vec<PlaceLayer> =
            Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
        let industry = (layers.iter_mut().find(|l| l.layer == Layer::Industry)).unwrap();
        (industry.receivers[0].contributors).insert(1, heard(1, 2.0, 6.0));
        (industry.receivers[1].contributors).insert(1, heard(1, 6.0, 2.0));
        let pilot = [heard(2, 1.0, 3.0)];
        let energy = HashMap::from([(1, [10.0, 0.0, 0.0]), (2, [1.0, 1.0, 1.0])]);
        let merged = merge_contributors(&layers, &place, None, Some((&energy, &[], &pilot)));
        let bands = |key: u64| {
            let c = merged.iter().find(|c| c.group_key == key).unwrap();
            (c.energy, c.band_hours[0], c.band_hours[4], c.band_hours[1])
        };
        // 10 by day for 12 hours: 120 band-hours, half in each band as the two receivers' mean.
        assert_eq!(bands(1), ([10.0, 0.0, 0.0], 60.0, 60.0, 0.0));
        // 1 in every period, 24 band-hours, in the pilot's 1 to 3.
        assert_eq!(bands(2), ([1.0, 1.0, 1.0], 6.0, 18.0, 0.0));
    }

    /// Asking for a source id absent from a building returns zero pieces and no façade (never
    /// naming façade 0 on a zero-energy tie).
    #[test]
    fn absent_source_id_on_building_names_no_facade() {
        let tile = TileId { x: 2212, y: 1387 };
        let frame = LocalFrame::at(tile.centre());
        let weather = PlaceWeather {
            favourable: FavourableProbability {
                by_sector: [[0.5; SECTORS]; PERIODS],
            },
            alpha_db_per_km: [0.0; BANDS],
        };
        let mut ground = Ground::new(frame, tile, 1, None);
        ground.insert(tile, None);
        let mut obstacles = Scene::new(frame);
        obstacles.insert_all(vec![(tile, None)]);
        let place = two_facade_place(frame, tile, weather);
        let receivers: Vec<Receiver<'_, '_>> = place
            .receivers
            .iter()
            .map(|r| Receiver {
                ground: &ground,
                obstacles: &obstacles,
                position: r.position,
                altitude_m: r.altitude_m,
                weather,
                reflection_db: r.reflection_db,
                own_footprint: 0,
            })
            .collect();
        let mut layers: Vec<PlaceLayer> =
            Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
        let attrs = Attributes::default();
        let (pieces, arrival) = evaluate_opened_source(
            &mut layers,
            &place,
            &receivers,
            &[],
            &[999_999],
            None,
            &attrs,
        )
        .unwrap();
        let arrival = arrival.expect("building query with source key returns arrival summary");
        assert!(pieces.is_empty());
        assert_eq!(arrival.pieces, 0);
        assert!(
            arrival.facade.is_none(),
            "absent source id must not name façade 0, got {:?}",
            arrival.facade
        );

        // Nonempty candidate list where every piece lies beyond `GROUND_REACH_M`: must also yield
        // `arrival.pieces == 0` and `arrival.facade == None` via the post-evaluation guard.
        let mut far_attrs = Attributes::default();
        let list = far_attrs.push(vec![crate::candidates::SourceAttribute {
            layer: Layer::Road,
            height_m: 0.5,
            ground_percent: 0,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            home_plant: false,
            group_key: 888_888,
            energy: [[1.0; BANDS]; PERIODS],
            lden_power: 1.0,
        }]);
        let far_dist = GROUND_REACH_M + 500.0;
        let far_cand = crate::candidates::Candidate {
            layer: Layer::Road,
            line: false,
            order: 1.0,
            display: DisplayRef {
                ring: 1,
                tile: 0,
                attribute: 0,
            },
            group_key: 888_888,
            attribute: crate::candidates::AttributeRef { list, index: 0 },
            ends_m: [[far_dist, 0.0], [far_dist, 0.0]],
            deck_m: None,
            distance_m: far_dist,
            bound: [1.0; PERIODS],
        };
        let (pieces_far, arrival_far) = evaluate_opened_source(
            &mut layers,
            &place,
            &receivers,
            &[far_cand],
            &[888_888],
            None,
            &far_attrs,
        )
        .unwrap();
        let arrival_far =
            arrival_far.expect("building query with out-of-reach source returns summary");
        assert!(pieces_far.is_empty());
        assert_eq!(arrival_far.pieces, 0);
        assert!(
            arrival_far.facade.is_none(),
            "out-of-reach source must not name façade 0, got {:?}",
            arrival_far.facade
        );
    }
}
