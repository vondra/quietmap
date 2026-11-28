//! Progressive noise answers at a clicked place (one outdoor receiver or all exposed façades of
//! an enclosing building) from prepared sources, aircraft, terrain, yearly weather and heatmap
//! surroundings.

use crate::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver, FLIGHT_KINDS};
use crate::aircraft::flights::FlightTotals;
use crate::aircraft::horizons::{Horizons, TERRAIN_REACH_M};
use crate::aircraft::place::evaluate_ring_aircraft;
use crate::aircraft::rolls::{ROLL_REACH_M, RollSums, roll_sums};
use crate::aircraft::{FlightPasses, reads_fine_boxes};
use crate::building::BuildingClick;
use crate::candidates::{
    Attributes, Candidate, GROUND_REACH_M, TileCandidates, collect, collect_for_box,
};
use crate::evaluate::{Receiver, Scratch};
use crate::obstacles::Scene;
use crate::place::io::{DisplayCache, anchor_ring1, parse_ring_into_scene};
use crate::place::reduce::{finalize_place, partial_place};
use crate::place::rows::{attach_row_lines, evaluate_opened_source};
use crate::place::select::{PlaceLayer, eval_pair, select_place};
use crate::place::{Place, building_anchor, ring_capacity};
use crate::release::{Release, RingFiles};
use crate::scene::Ground;
use crate::selection::LayerSelection;
use crate::surroundings::{self, SurroundingsArchives};
use crate::update::{Statistics, Update, empty_answer};
use physics::bands::PERIODS;
use physics::bound::receiver_bound;
use physics::doc29::atmosphere::PlaceAtmosphere;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::OnceLock;
use tiles::Kind;
use tiles::geo::{LocalFrame, Mercator, TileId};
use tiles::sources::{Layer, Sources, display_fields};
use tiles::terrain::Terrain;

/// Receiver height above the ground (END assessment height).
pub const RECEIVER_HEIGHT_M: f64 = 4.0;

#[derive(Default)]
pub struct Options {
    /// Evaluate every candidate and box at every receiver (exact reference); stop rules are off.
    pub exact: bool,
    /// The groups whose sound path the final update lists: every piece of them, each evaluated
    /// with certainty (an opened row's parts); none lists nothing.
    pub source: Vec<u64>,
    /// Of those, list only the piece of this rank (loudest first) with each ray's ground and walls.
    pub piece: Option<usize>,
    /// Resolved heatmap PMTiles archives for computing the 200 m outdoor surroundings mean.
    pub surroundings: Option<SurroundingsArchives>,
}

/// Distance from `receiver` (click metres) to the edge of the block of rings up to `ring`.
fn covered_radius_m(frame: &LocalFrame, centre: TileId, ring: u32, receiver: [f64; 2]) -> f64 {
    let k = f64::from(ring);
    let origin = frame.to_mercator(receiver);
    let west = (origin.x - (f64::from(centre.x) - k)) * frame.east_m_per_unit;
    let east = (f64::from(centre.x) + k + 1.0 - origin.x) * frame.east_m_per_unit;
    let north = (origin.y - (f64::from(centre.y) - k)).max(0.0) * frame.north_m_per_unit;
    let south = (f64::from(centre.y) + k + 1.0 - origin.y).max(0.0) * frame.north_m_per_unit;
    let north = if f64::from(centre.y) - k <= 0.0 {
        f64::INFINITY
    } else {
        north
    };
    let south = if f64::from(centre.y) + k + 1.0 >= f64::from(tiles::geo::TILES_PER_AXIS) {
        f64::INFINITY
    } else {
        south
    };
    west.min(east).min(north).min(south)
}

/// The rings to read for a receiver at `receiver`: until `reach_m` is covered.
pub(crate) fn rings_needed(
    frame: &LocalFrame,
    centre: TileId,
    receiver: [f64; 2],
    reach_m: f64,
) -> u32 {
    (1..)
        .find(|&ring| covered_radius_m(frame, centre, ring, receiver) >= reach_m)
        .unwrap_or(1)
}

/// A source's display record in `sources` (the record of its attribute), its values named by its
/// layer's fields: what the visitor reads of it and where its traffic and events are read.
pub fn display_fields_of(
    sources: &Sources,
    attribute: u32,
    layer: Layer,
) -> Result<serde_json::Value, String> {
    let values = sources.display(attribute).map_err(|e| e.to_string())?;
    let object: serde_json::Map<String, serde_json::Value> = display_fields(layer)
        .iter()
        .map(|field| field.name.to_string())
        .zip(values)
        .collect();
    Ok(serde_json::Value::Object(object))
}

/// Answers a click in one unified ring loop over a place of weighted receivers: one outdoor point
/// of weight 1, or every exposed façade receiver of an exterior-anchored building.
pub fn answer(
    release: &Release,
    lat: f64,
    lon: f64,
    options: &Options,
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    let click_origin = Mercator::from_degrees(lat, lon);
    let click_frame = LocalFrame::at(click_origin);
    let click_centre = TileId::containing(click_origin);

    let weather_started = std::time::Instant::now();
    let click_weather = physics::weather::read_place(&release.weather_path, lat, lon)?;
    let mut read_seconds = weather_started.elapsed().as_secs_f64();
    let unm_started = std::time::Instant::now();
    let click_unmodelled_q = tiles::unmodelled::query_file(&release.unmodelled_path, lat, lon)?;
    read_seconds += unm_started.elapsed().as_secs_f64();

    // Read ring 1 around the click to detect whether the click lands outdoors or inside a building.
    let click_r1_tiles = [click_centre.ring(0), click_centre.ring(1)].concat();
    let click_r1_kinds = vec![
        Kind::Terrain,
        Kind::Obstacles,
        Kind::Sources,
        Kind::Aircraft,
        Kind::AircraftFar,
        Kind::AircraftRolls,
    ];
    let click_r1 = RingFiles::read(
        release,
        click_r1_tiles,
        click_r1_kinds,
        |tile, kind| match kind {
            Kind::Aircraft => reads_fine_boxes(&click_frame, tile),
            Kind::AircraftFar => !reads_fine_boxes(&click_frame, tile),
            _ => true,
        },
    )?;
    let (mut reads, mut bytes) = (
        click_r1.tile_count + 1 + click_unmodelled_q.reads,
        click_r1.bytes + click_unmodelled_q.bytes,
    );
    let click_unmodelled = click_unmodelled_q.sites;
    read_seconds += click_r1.read_seconds;

    // Parse click ring 1 obstacles to determine whether we re-anchor to a building exterior.
    let mut click_obs = Scene::new(click_frame);
    let mut click_ro = Vec::with_capacity(click_r1.tiles.len());
    for (i, &t) in click_r1.tiles.iter().enumerate() {
        let parsed = click_r1
            .file(i, Kind::Obstacles)
            .map(tiles::obstacles::Obstacles::parse)
            .transpose()
            .map_err(|e| e.to_string())?;
        click_ro.push((t, parsed));
    }
    click_obs.insert_all(click_ro);
    let click_footprint = click_obs.enclosing_building([0.0, 0.0])?;
    drop(click_obs);

    // Resolve the canonical frame, ring 1 files, weather and unmodelled sites.
    let (
        anchor_info,
        frame,
        centre,
        weather,
        unmodelled,
        ring1_files,
        most_ground_rings,
        most_aircraft_rings,
    ) = if let Some(fp) = click_footprint {
        let Some((anchor, exterior_seed)) = building_anchor(&click_frame, &fp) else {
            let mut ground = Ground::new(
                click_frame,
                click_centre,
                1,
                Some(release.year_root.clone()),
            );
            let mut obstacles = Scene::new(click_frame);
            let mut roll_atm = HashMap::new();
            let mut rolls = Vec::new();
            parse_ring_into_scene(
                release,
                &click_r1,
                true,
                true,
                &mut ground,
                &mut obstacles,
                &mut roll_atm,
                &mut rolls,
            )?;
            let surr = match &options.surroundings {
                Some(archives) => surroundings::compute(&click_frame, &obstacles, None, archives)?,
                None => None,
            };
            let empty_sels: Vec<LayerSelection> =
                Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
            return empty_answer(
                lat,
                lon,
                click_frame,
                &ground,
                BuildingClick {
                    footprint_id: fp.id,
                    height_m: fp.height_m,
                    receivers: 0,
                },
                &empty_sels,
                &click_unmodelled,
                surr,
                (reads, bytes, read_seconds, started),
                emit,
            );
        };
        let frame = LocalFrame::at(anchor);
        let centre = TileId::containing(anchor);
        let (alat, alon) = anchor.to_degrees();
        let ws = std::time::Instant::now();
        let weather = physics::weather::read_place(&release.weather_path, alat, alon)?;
        let unmodelled = tiles::unmodelled::query_file(&release.unmodelled_path, alat, alon)?.sites;
        read_seconds += ws.elapsed().as_secs_f64();
        let (r1, ex_reads, ex_bytes, ex_s) =
            anchor_ring1(release, &click_frame, &click_r1, &frame, centre)?;
        reads += ex_reads;
        bytes += ex_bytes;
        read_seconds += ex_s;
        let (mg, ma) = ring_capacity(&frame, centre);
        (
            Some((anchor, exterior_seed)),
            frame,
            centre,
            weather,
            unmodelled,
            r1,
            mg,
            ma,
        )
    } else {
        let mg = rings_needed(&click_frame, click_centre, [0.0, 0.0], GROUND_REACH_M) + 1;
        let ma = rings_needed(&click_frame, click_centre, [0.0, 0.0], AIRCRAFT_REACH_M) + 1;
        (
            None,
            click_frame,
            click_centre,
            click_weather,
            click_unmodelled,
            click_r1,
            mg,
            ma,
        )
    };

    let rings: Vec<OnceLock<RingFiles>> = (0..=most_ground_rings.max(most_aircraft_rings))
        .map(|_| OnceLock::new())
        .collect();
    let _ = rings[1].set(ring1_files);

    let mut ground = Ground::new(
        frame,
        centre,
        most_ground_rings,
        Some(release.year_root.clone()),
    );
    let mut obstacles = Scene::new(frame);
    let mut roll_atmospheres: HashMap<tiles::square::Square, PlaceAtmosphere> = HashMap::new();
    let mut rolls_read = Vec::new();
    let mut attributes = Attributes::default();
    let (mut candidate_seconds, mut evaluate_seconds) = (0.0f64, 0.0f64);

    let c1_started = std::time::Instant::now();
    let (ring1_sources, ring1_ac) = parse_ring_into_scene(
        release,
        rings[1].get().expect("ring 1 set"),
        true,
        true,
        &mut ground,
        &mut obstacles,
        &mut roll_atmospheres,
        &mut rolls_read,
    )?;
    let mut terrain_rings = 1u32;

    let place = if let Some((anchor, exterior_seed)) = anchor_info {
        let click_in_anchor = frame.to_metres(click_origin);
        let footprint = obstacles
            .enclosing_building(click_in_anchor)?
            .ok_or("building disappeared after exterior re-anchoring")?;
        let p = Place::building(
            anchor,
            exterior_seed,
            frame,
            centre,
            weather,
            unmodelled,
            footprint,
            &ground,
            &mut obstacles,
        )?;
        if p.receivers.is_empty() {
            let b = p.building.as_ref().expect("building");
            let surr = match &options.surroundings {
                Some(archives) => {
                    surroundings::compute(&frame, &obstacles, Some(&b.footprint), archives)?
                }
                None => None,
            };
            let empty_sels: Vec<LayerSelection> =
                Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
            return empty_answer(
                lat,
                lon,
                frame,
                &ground,
                b.click,
                &empty_sels,
                &p.unmodelled,
                surr,
                (reads, bytes, read_seconds, started),
                emit,
            );
        }
        p
    } else {
        Place::outdoor(
            click_origin,
            lat,
            lon,
            frame,
            centre,
            weather,
            unmodelled,
            &ground,
            &mut obstacles,
        )?
    };

    let rx_count = place.receivers.len();
    let max_reflection = place
        .receivers
        .iter()
        .map(|r| r.reflection_db)
        .fold(0.0, f64::max);
    let collect_gain = receiver_bound(
        place.weather.favourable.maximum(),
        max_reflection,
        place.weather.alpha_db_per_km,
    );
    let ground_rings = place.rings_needed(GROUND_REACH_M).min(most_ground_rings);
    let aircraft_rings = place
        .rings_needed(AIRCRAFT_REACH_M)
        .min(most_aircraft_rings);
    let horizon_rings = place.rings_needed(TERRAIN_REACH_M).min(most_ground_rings);
    let total_rings = ground_rings.max(aircraft_rings);

    let mut layers: Vec<PlaceLayer> = Layer::ALL
        .iter()
        .map(|&l| PlaceLayer::new(l, rx_count))
        .collect();
    let mut kept_source_candidates: Vec<Candidate> = Vec::new();
    let collect_ring = |ring: u32,
                        ring_sources: Vec<(usize, TileId, Sources<'_>)>,
                        attributes: &mut Attributes,
                        layers: &mut [PlaceLayer],
                        obstacles: &Scene<'_>,
                        kept: &mut Vec<Candidate>|
     -> Result<(), String> {
        let own_parts = place
            .building
            .as_ref()
            .map(|b| obstacles.building_parts(b.footprint.id).into_vec());
        let collected: Vec<Result<TileCandidates, String>> = ring_sources
            .par_iter()
            .map(|(tile_index, tile, sources)| {
                if place.is_single() {
                    collect(
                        sources,
                        *tile,
                        (ring as u16, *tile_index as u16),
                        &place.frame,
                        place.receivers[0].position,
                        GROUND_REACH_M,
                        &collect_gain,
                    )
                } else {
                    collect_for_box(
                        sources,
                        *tile,
                        (ring as u16, *tile_index as u16),
                        &place.frame,
                        (place.rx_low, place.rx_high),
                        GROUND_REACH_M,
                        &collect_gain,
                    )
                }
            })
            .collect();
        for result in collected {
            let (tile_attrs, cands) = result?;
            let list = attributes.push(tile_attrs);
            for mut c in cands {
                c.attribute.list = list;
                if let (Some(b), Some(parts)) = (&place.building, &own_parts) {
                    let src = &attributes[c.attribute];
                    if src.home_plant
                        && src.footprint_id == b.footprint.id
                        && obstacles.footprint_owns_point_among(parts, &b.footprint, c.ends_m[0])
                    {
                        continue;
                    }
                }
                layers[c.layer as usize].candidates_seen += 1;
                if !options.source.is_empty() && options.source.contains(&c.group_key) {
                    kept.push(c.clone());
                }
                layers[c.layer as usize].pending.push(c);
            }
        }
        Ok(())
    };
    collect_ring(
        1,
        ring1_sources,
        &mut attributes,
        &mut layers,
        &obstacles,
        &mut kept_source_candidates,
    )?;
    candidate_seconds += c1_started.elapsed().as_secs_f64();

    let eval_start_1 = std::time::Instant::now();
    let (aircraft_events, ev_reads, ev_bytes) =
        crate::aircraft::events::events_at(&release.year_root, place.anchor)?;
    reads += ev_reads;
    bytes += ev_bytes;

    // Terrain up to horizon reach before building complete horizons for every receiver.
    if horizon_rings > terrain_rings {
        let tiles = ((terrain_rings + 1)..=horizon_rings)
            .flat_map(|r| place.centre.ring(r))
            .collect();
        let terrain = RingFiles::read(release, tiles, vec![Kind::Terrain], |_, _| true)?;
        let parsed: Vec<_> = (0..terrain.tiles.len())
            .into_par_iter()
            .map(|i| {
                terrain
                    .file(i, Kind::Terrain)
                    .map(Terrain::parse)
                    .transpose()
                    .map_err(|e| e.to_string())
            })
            .collect();
        for (&tile, parsed) in terrain.tiles.iter().zip(parsed) {
            ground.insert(tile, parsed?);
        }
        reads += terrain.tile_count;
        bytes += terrain.bytes;
        read_seconds += terrain.read_seconds;
        evaluate_seconds -= terrain.read_seconds;
        terrain_rings = horizon_rings;
    }
    let horizons: Vec<Horizons> = place
        .receivers
        .par_iter()
        .map(|r| Horizons::build(&ground, &obstacles, r.position, r.altitude_m, 0))
        .collect::<Result<_, _>>()?;
    let anchor_altitude_m = if place.is_single() {
        place.receivers[0].altitude_m
    } else {
        ground.at([0.0, 0.0])?.height_m + RECEIVER_HEIGHT_M
    };
    let anchor_horizons = if let Some(b) = &place.building {
        Some(Horizons::build(
            &ground,
            &obstacles,
            [0.0, 0.0],
            anchor_altitude_m,
            b.footprint.id,
        )?)
    } else {
        None
    };
    let anchor_ac_rx = AircraftReceiver {
        position: [0.0, 0.0],
        altitude_m: anchor_altitude_m,
    };
    let ac_receivers: Vec<AircraftReceiver> = place
        .receivers
        .iter()
        .map(|r| AircraftReceiver {
            position: r.position,
            altitude_m: r.altitude_m,
        })
        .collect();
    let mut flights = FlightTotals::default().in_atmosphere(&place.weather.alpha_db_per_km);
    let mut flight_energy = vec![[0.0; PERIODS]; rx_count];
    let mut flight_passes = vec![FlightPasses::default(); rx_count];
    let mut flight_kinds = vec![[0.0; FLIGHT_KINDS]; rx_count];

    let mut ring1_ac = Some(ring1_ac);
    for ring in 1..=total_rings {
        let eval_started = if ring == 1 {
            eval_start_1
        } else {
            let tiles = place.centre.ring(ring);
            let reads_ground = ring <= ground_rings;
            let reads_terrain = reads_ground && ring > terrain_rings;
            let mut kinds = Vec::new();
            if reads_terrain {
                kinds.push(Kind::Terrain);
            }
            if reads_ground {
                kinds.extend([Kind::Obstacles, Kind::Sources]);
            }
            if ring <= aircraft_rings {
                kinds.extend([Kind::Aircraft, Kind::AircraftFar, Kind::AircraftRolls]);
            }
            let fine = |tile: TileId| reads_fine_boxes(&place.frame, tile);
            let cell = &rings[ring as usize];
            let _ = cell.set(RingFiles::read(
                release,
                tiles,
                kinds,
                |tile, kind| match kind {
                    Kind::Sources => place.tile_gap_m(tile) <= GROUND_REACH_M + 1.0,
                    Kind::Aircraft => fine(tile),
                    Kind::AircraftFar => {
                        !fine(tile) && place.tile_gap_m(tile) <= AIRCRAFT_REACH_M + 1.0
                    }
                    Kind::AircraftRolls => place.tile_gap_m(tile) <= ROLL_REACH_M + 1.0,
                    _ => true,
                },
            )?);
            let read = cell.get().expect("ring just read");
            reads += read.tile_count;
            bytes += read.bytes;
            read_seconds += read.read_seconds;
            let cs = std::time::Instant::now();
            let (ring_sources, ring_ac) = parse_ring_into_scene(
                release,
                read,
                reads_terrain,
                reads_ground,
                &mut ground,
                &mut obstacles,
                &mut roll_atmospheres,
                &mut rolls_read,
            )?;
            if reads_terrain {
                terrain_rings = ring;
            }
            collect_ring(
                ring,
                ring_sources,
                &mut attributes,
                &mut layers,
                &obstacles,
                &mut kept_source_candidates,
            )?;
            ring1_ac = Some(ring_ac);
            candidate_seconds += cs.elapsed().as_secs_f64();
            std::time::Instant::now()
        };

        let ring_ac_tiles = ring1_ac.take().unwrap_or_default();
        let evaluate_rolls = ring >= ground_rings && !rolls_read.is_empty();
        let rolls_slice = if evaluate_rolls {
            std::mem::take(&mut rolls_read)
        } else {
            Vec::new()
        };
        let anchor_h = anchor_horizons.as_ref().unwrap_or(&horizons[0]);
        let box_results = evaluate_ring_aircraft(
            &ring_ac_tiles,
            &place.frame,
            &ac_receivers,
            &horizons,
            (anchor_ac_rx, anchor_h),
            &mut flights,
            options.exact,
            place.ring_seed(lat, lon, ring),
        );
        let roll_results: Vec<RollSums> = if evaluate_rolls {
            (0..rx_count)
                .into_par_iter()
                .map(|rx| roll_sums(&rolls_slice, &place.frame, ac_receivers[rx], &horizons[rx]))
                .collect()
        } else {
            vec![RollSums::default(); rx_count]
        };
        let ac_layer = &mut layers[Layer::Aircraft as usize];
        for (rx, (rf, rr)) in box_results.into_iter().zip(roll_results).enumerate() {
            for ((ac_e, fl_e), (box_e, roll_e)) in ac_layer.receivers[rx]
                .energy
                .iter_mut()
                .zip(flight_energy[rx].iter_mut())
                .zip(rf.energy.into_iter().zip(rr.energy))
            {
                let heard = box_e + roll_e;
                *ac_e += heard;
                *fl_e += heard;
            }
            flight_passes[rx].add(&rf.passes);
            flight_passes[rx].add(&rr.passes);
            for (kind, (boxes, rolls)) in flight_kinds[rx]
                .iter_mut()
                .zip(rf.kinds.into_iter().zip(rr.kinds))
            {
                *kind += boxes + rolls;
            }
            let count = rf.heard + rr.heard;
            ac_layer.receivers[rx].evaluated += count;
            ac_layer.receivers[rx].covered += count;
        }
        ac_layer.candidates_seen = ac_layer
            .receivers
            .iter()
            .map(|r| r.covered)
            .max()
            .unwrap_or(0);
        ac_layer.evaluated_pairs = ac_layer.receivers.iter().map(|r| r.evaluated).sum();

        let eval_receivers: Vec<Receiver<'_, '_>> = place
            .receivers
            .iter()
            .map(|r| Receiver {
                ground: &ground,
                obstacles: &obstacles,
                position: r.position,
                altitude_m: r.altitude_m,
                weather: place.weather,
                reflection_db: r.reflection_db,
                own_footprint: 0,
            })
            .collect();

        if !options.source.is_empty() {
            for layer in &mut layers {
                let (asked, rest): (Vec<Candidate>, Vec<Candidate>) =
                    std::mem::take(&mut layer.pending)
                        .into_iter()
                        .partition(|c| options.source.contains(&c.group_key));
                layer.pending = rest;
                if asked.is_empty() {
                    continue;
                }
                if place.is_single() {
                    layer.receivers[0].evaluate_kept(asked, &eval_receivers[0], &attributes)?;
                } else {
                    let tasks: Vec<(usize, usize)> = (0..rx_count)
                        .flat_map(|rx| (0..asked.len()).map(move |ci| (rx, ci)))
                        .collect();
                    let evals: Vec<Result<Option<_>, String>> = tasks
                        .par_iter()
                        .map_init(Scratch::default, |scratch, &(rx, ci)| {
                            eval_pair(&eval_receivers[rx], &asked[ci], &attributes, scratch)
                        })
                        .collect();
                    for ((rx, _), res) in tasks.into_iter().zip(evals) {
                        if let Some((local, received)) = res? {
                            layer.receivers[rx].add(&local, &received);
                        } else {
                            layer.receivers[rx].covered += 1;
                        }
                    }
                }
            }
        }

        select_place(
            &mut layers,
            &place,
            &eval_receivers,
            &attributes,
            options.exact,
            place.ring_seed(lat, lon, ring),
        )?;
        evaluate_seconds += eval_started.elapsed().as_secs_f64();

        let last_ring = ring == total_rings;
        let cache = DisplayCache::new(&rings);
        let (pieces, arrival) = if last_ring && !options.source.is_empty() {
            evaluate_opened_source(
                &mut layers,
                &place,
                &eval_receivers,
                &kept_source_candidates,
                &options.source,
                options.piece,
                &attributes,
            )?
        } else {
            (Vec::new(), None)
        };

        let mut listed_flights = flights.loudest();
        let mut out = if !last_ring {
            partial_place(&layers, &place)
        } else {
            let mut fin = finalize_place(
                &mut layers,
                &place,
                &eval_receivers,
                &listed_flights,
                &flight_energy,
                &flight_passes,
                &flight_kinds,
                &attributes,
                &cache,
                options.exact,
                place.ring_seed(lat, lon, ring),
            )?;
            if options.source.is_empty() {
                let ts = std::time::Instant::now();
                let (lines_res, tracks_res) = rayon::join(
                    || attach_row_lines(&mut fin.rows, &rings, &place, &obstacles),
                    || {
                        crate::aircraft::tracks::attach(
                            &release.year_root,
                            &mut listed_flights,
                            [place.anchor_lat, place.anchor_lon],
                        )
                    },
                );
                lines_res?;
                let (track_files, track_bytes) = tracks_res?;
                reads += track_files;
                bytes += track_bytes;
                read_seconds += ts.elapsed().as_secs_f64();
            }
            fin
        };

        let surroundings_out = if last_ring {
            match &options.surroundings {
                Some(archives) => surroundings::compute(
                    &place.frame,
                    &obstacles,
                    place.building.as_ref().map(|b| &b.footprint),
                    archives,
                )?,
                None => None,
            }
        } else {
            None
        };

        let display_record = |display, layer| cache.record(display, layer);
        let (fine_tiles, fine_bytes) = ground.fine_read();
        let update = Update {
            partial: !last_ring,
            percentiles: out.percentiles,
            loudness: out.loudness,
            rest_share: out.rest_share,
            aircraft_kinds: out.aircraft_kinds,
            aircraft_events: Some(aircraft_events),
            lat,
            lon,
            frame: place.frame,
            receiver_altitude_m: anchor_altitude_m,
            reflection_db: if place.is_single() {
                place.receivers[0].reflection_db
            } else {
                0.0
            },
            weather: last_ring.then_some(place.weather),
            building: place.building.as_ref().map(|b| b.click),
            surroundings: surroundings_out,
            layers: std::mem::take(&mut out.layers),
            rows: std::mem::take(&mut out.rows),
            flights: listed_flights,
            unmodelled: &place.unmodelled,
            pieces,
            arrival,
            statistics: Statistics {
                rings_read: ring,
                reads: reads + fine_tiles as usize,
                bytes: bytes + fine_bytes,
                read_seconds,
                candidate_seconds,
                evaluate_seconds,
                elapsed_seconds: started.elapsed().as_secs_f64(),
            },
            display_record: &display_record,
        };
        emit(&update)?;
    }
    Ok(())
}
