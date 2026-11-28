//! Click ring-1 classification, exterior anchor resolution, terrain horizon loading, per-ring
//! candidate collection and non-fatal optional surroundings evaluation for `answer::answer`.

use crate::aircraft::boxes::AIRCRAFT_REACH_M;
use crate::aircraft::horizons::{Horizons, TERRAIN_REACH_M};
use crate::aircraft::reads_fine_boxes;
use crate::answer::{Options, rings_needed};
use crate::building::BuildingClick;
use crate::candidates::{
    Attributes, Candidate, GROUND_REACH_M, TileCandidates, collect, collect_for_box,
};
use crate::obstacles::{Footprint, Scene};
use crate::place::io::{
    anchor_ring1, parse_ring_into_scene, parse_ring1_obstacles, ring1_matches_anchor,
};
use crate::place::select::PlaceLayer;
use crate::place::{Place, building_anchor, ring_capacity};
use crate::release::{Release, RingFiles};
use crate::scene::Ground;
use crate::selection::LayerSelection;
use crate::surroundings::{self, Surroundings, SurroundingsArchives};
use crate::update::{Update, empty_answer};
use physics::bound::ReceiverBound;
use physics::weather::PlaceWeather;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::OnceLock;
use tiles::Kind;
use tiles::geo::{LocalFrame, Mercator, TileId};
use tiles::sources::{Layer, Sources};
use tiles::terrain::Terrain;

/// Resolved click frame, ring-1 files, obstacle scene, weather, unmodelled sites and I/O counters.
pub(crate) struct ResolvedRing1<'a> {
    pub anchor_info: Option<(Mercator, u64)>,
    pub frame: LocalFrame,
    pub centre: TileId,
    pub weather: PlaceWeather,
    pub unmodelled: Vec<tiles::unmodelled::NearbySite>,
    pub ring1_files: &'a RingFiles,
    pub obstacles: Scene<'a>,
    pub ring1_obstacles_parsed: bool,
    pub most_ground_rings: u32,
    pub most_aircraft_rings: u32,
    pub reads: usize,
    pub bytes: u64,
    pub read_seconds: f64,
}

/// Outcome of ring-1 click classification: either a degenerate building already answered or a
/// resolved place ready for the ring loop.
pub(crate) enum ClickSetup<'a> {
    Answered,
    Resolved(Box<ResolvedRing1<'a>>),
}

/// Computes optional 200 m outdoor surroundings; any archive or decode error is logged once to
/// stderr and degrades to `None` so the noise answer is still emitted.
pub(crate) fn compute_surroundings(
    frame: &LocalFrame,
    obstacles: &Scene<'_>,
    footprint: Option<&Footprint>,
    archives: Option<&SurroundingsArchives>,
) -> Option<Surroundings> {
    let archives = archives?;
    match surroundings::compute(frame, obstacles, footprint, archives) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("qm-popup: surroundings failed: {error}");
            None
        }
    }
}

/// Reads yearly weather and nearby unmodelled sites once at `(lat, lon)`.
fn read_weather_and_unmodelled(
    release: &Release,
    lat: f64,
    lon: f64,
    reads: &mut usize,
    bytes: &mut u64,
    read_seconds: &mut f64,
) -> Result<(PlaceWeather, Vec<tiles::unmodelled::NearbySite>), String> {
    let weather_started = std::time::Instant::now();
    let weather = physics::weather::read_place(&release.weather_path, lat, lon)?;
    *read_seconds += weather_started.elapsed().as_secs_f64();
    let unm_started = std::time::Instant::now();
    let unmodelled_query = tiles::unmodelled::query_file(&release.unmodelled_path, lat, lon)?;
    *read_seconds += unm_started.elapsed().as_secs_f64();
    *reads += 1 + unmodelled_query.reads;
    *bytes += physics::weather::PLACE_BYTES + unmodelled_query.bytes;
    Ok((weather, unmodelled_query.sites))
}

/// Step 1 & 2 of `answer`: reads click ring 1, detects whether the click lands outdoors or inside
/// a building footprint, reads weather and unmodelled sites once at the resolved anchor, and
/// reuses the parsed obstacle scene whenever ring-1 tiles match.
#[allow(clippy::too_many_arguments)]
pub(crate) fn classify_click_and_anchor<'a>(
    release: &Release,
    lat: f64,
    lon: f64,
    click_origin: Mercator,
    options: &Options,
    started: std::time::Instant,
    click_r1_cell: &'a OnceLock<RingFiles>,
    anchor_r1_cell: &'a OnceLock<RingFiles>,
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<ClickSetup<'a>, String> {
    let click_frame = LocalFrame::at(click_origin);
    let click_centre = TileId::containing(click_origin);

    let click_r1_tiles = [click_centre.ring(0), click_centre.ring(1)].concat();
    let click_r1_kinds = vec![
        Kind::Terrain,
        Kind::Obstacles,
        Kind::Sources,
        Kind::Aircraft,
        Kind::AircraftFar,
        Kind::AircraftRolls,
    ];
    let click_r1_owned =
        RingFiles::read(
            release,
            click_r1_tiles,
            click_r1_kinds,
            |tile, kind| match kind {
                Kind::Aircraft => reads_fine_boxes(&click_frame, tile),
                Kind::AircraftFar => !reads_fine_boxes(&click_frame, tile),
                _ => true,
            },
        )?;
    let (mut reads, mut bytes, mut read_seconds) = (
        click_r1_owned.tile_count,
        click_r1_owned.bytes,
        click_r1_owned.read_seconds,
    );
    let _ = click_r1_cell.set(click_r1_owned);
    let click_r1 = click_r1_cell.get().expect("click ring 1 set");

    let mut click_obs = parse_ring1_obstacles(click_frame, click_r1)?;
    let click_footprint = click_obs.enclosing_building([0.0, 0.0])?;

    let Some(footprint) = click_footprint else {
        let (weather, unmodelled) = read_weather_and_unmodelled(
            release,
            lat,
            lon,
            &mut reads,
            &mut bytes,
            &mut read_seconds,
        )?;
        let most_ground_rings =
            rings_needed(&click_frame, click_centre, [0.0, 0.0], GROUND_REACH_M) + 1;
        let most_aircraft_rings =
            rings_needed(&click_frame, click_centre, [0.0, 0.0], AIRCRAFT_REACH_M) + 1;
        return Ok(ClickSetup::Resolved(Box::new(ResolvedRing1 {
            anchor_info: None,
            frame: click_frame,
            centre: click_centre,
            weather,
            unmodelled,
            ring1_files: click_r1,
            obstacles: click_obs,
            ring1_obstacles_parsed: true,
            most_ground_rings,
            most_aircraft_rings,
            reads,
            bytes,
            read_seconds,
        })));
    };

    let Some((anchor, exterior_seed)) = building_anchor(&click_frame, &footprint) else {
        let (_, click_unmodelled) = read_weather_and_unmodelled(
            release,
            lat,
            lon,
            &mut reads,
            &mut bytes,
            &mut read_seconds,
        )?;
        let mut ground = Ground::new(
            click_frame,
            click_centre,
            1,
            Some(release.year_root.clone()),
        );
        let mut roll_atm = HashMap::new();
        let mut rolls = Vec::new();
        parse_ring_into_scene(
            release,
            click_r1,
            true,
            false,
            &mut ground,
            &mut click_obs,
            &mut roll_atm,
            &mut rolls,
        )?;
        let surr = compute_surroundings(
            &click_frame,
            &click_obs,
            None,
            options.surroundings.as_ref(),
        );
        let empty_selections: Vec<LayerSelection> =
            Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
        empty_answer(
            lat,
            lon,
            click_frame,
            &ground,
            BuildingClick {
                footprint_id: footprint.id,
                height_m: footprint.height_m,
                receivers: 0,
            },
            &empty_selections,
            &click_unmodelled,
            surr,
            (reads, bytes, read_seconds, started),
            emit,
        )?;
        return Ok(ClickSetup::Answered);
    };

    let frame = LocalFrame::at(anchor);
    let centre = TileId::containing(anchor);
    let (anchor_lat, anchor_lon) = anchor.to_degrees();
    let (weather, unmodelled) = read_weather_and_unmodelled(
        release,
        anchor_lat,
        anchor_lon,
        &mut reads,
        &mut bytes,
        &mut read_seconds,
    )?;
    let (ring1_files, obstacles, ring1_obstacles_parsed) =
        if ring1_matches_anchor(&click_frame, click_centre, &frame, centre) {
            click_obs.reframe(frame);
            (click_r1, click_obs, true)
        } else {
            drop(click_obs);
            let (anchor_r1_owned, extra_reads, extra_bytes, extra_seconds) =
                anchor_ring1(release, &click_frame, click_r1, &frame, centre)?;
            reads += extra_reads;
            bytes += extra_bytes;
            read_seconds += extra_seconds;
            let _ = anchor_r1_cell.set(anchor_r1_owned);
            let anchor_r1 = anchor_r1_cell.get().expect("anchor ring 1 set");
            (anchor_r1, Scene::new(frame), false)
        };
    let (most_ground_rings, most_aircraft_rings) = ring_capacity(&frame, centre);

    Ok(ClickSetup::Resolved(Box::new(ResolvedRing1 {
        anchor_info: Some((anchor, exterior_seed)),
        frame,
        centre,
        weather,
        unmodelled,
        ring1_files,
        obstacles,
        ring1_obstacles_parsed,
        most_ground_rings,
        most_aircraft_rings,
        reads,
        bytes,
        read_seconds,
    })))
}

/// Collects all in-reach ground source candidates from `ring_sources` into `layers`, dropping a
/// building's own modelled home plant and keeping copies of any `--source` pieces.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_ring_candidates(
    place: &Place,
    collect_gain: &ReceiverBound,
    source_keys: &[u64],
    ring: u32,
    ring_sources: &[(usize, TileId, Sources<'_>)],
    attributes: &mut Attributes,
    layers: &mut [PlaceLayer],
    obstacles: &Scene<'_>,
    kept_source_candidates: &mut Vec<Candidate>,
) -> Result<(), String> {
    let own_parts = place
        .building
        .as_ref()
        .map(|b| obstacles.building_parts(b.footprint.id).into_vec());
    let collected: Vec<Result<TileCandidates, String>> = ring_sources
        .par_iter()
        .map(|(tile_index, tile, sources)| {
            if place.is_outdoor() {
                collect(
                    sources,
                    *tile,
                    (ring as u16, *tile_index as u16),
                    &place.frame,
                    place.receivers[0].position,
                    GROUND_REACH_M,
                    collect_gain,
                )
            } else {
                collect_for_box(
                    sources,
                    *tile,
                    (ring as u16, *tile_index as u16),
                    &place.frame,
                    (place.rx_low, place.rx_high),
                    GROUND_REACH_M,
                    collect_gain,
                )
            }
        })
        .collect();
    for result in collected {
        let (tile_attrs, candidates) = result?;
        let list = attributes.push(tile_attrs);
        for mut candidate in candidates {
            candidate.attribute.list = list;
            if let (Some(building), Some(parts)) = (&place.building, &own_parts) {
                let src = &attributes[candidate.attribute];
                if src.home_plant
                    && src.footprint_id == building.footprint.id
                    && obstacles.footprint_owns_point_among(
                        parts,
                        &building.footprint,
                        candidate.ends_m[0],
                    )
                {
                    continue;
                }
            }
            layers[candidate.layer as usize].candidates_seen += 1;
            if !source_keys.is_empty() && source_keys.contains(&candidate.group_key) {
                kept_source_candidates.push(candidate.clone());
            }
            layers[candidate.layer as usize].pending.push(candidate);
        }
    }
    Ok(())
}

/// Ensures terrain is loaded to [`TERRAIN_REACH_M`] and builds per-receiver + anchor horizons.
#[allow(clippy::too_many_arguments)]
pub(crate) fn load_terrain_and_build_horizons(
    release: &Release,
    place: &Place,
    anchor_altitude_m: f64,
    most_ground_rings: u32,
    terrain_rings: &mut u32,
    ground: &mut Ground,
    obstacles: &Scene<'_>,
    reads: &mut usize,
    bytes: &mut u64,
    read_seconds: &mut f64,
    evaluate_seconds: &mut f64,
) -> Result<(Vec<Horizons>, Option<Horizons>), String> {
    let horizon_rings = place.rings_needed(TERRAIN_REACH_M).min(most_ground_rings);
    if horizon_rings > *terrain_rings {
        let tiles = ((*terrain_rings + 1)..=horizon_rings)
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
        *reads += terrain.tile_count;
        *bytes += terrain.bytes;
        *read_seconds += terrain.read_seconds;
        *evaluate_seconds -= terrain.read_seconds;
        *terrain_rings = horizon_rings;
    }
    let horizons: Vec<Horizons> = place
        .receivers
        .par_iter()
        .map(|r| Horizons::build(ground, obstacles, r.position, r.altitude_m, 0))
        .collect::<Result<_, _>>()?;
    let anchor_horizons = if let Some(building) = &place.building {
        Some(Horizons::build(
            ground,
            obstacles,
            [0.0, 0.0],
            anchor_altitude_m,
            building.footprint.id,
        )?)
    } else {
        None
    };
    Ok((horizons, anchor_horizons))
}
