//! Progressive noise answers at a clicked place (one outdoor receiver or all exposed façades of
//! an enclosing building) from prepared sources, aircraft, terrain, yearly weather and heatmap
//! surroundings.

use crate::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver};
use crate::aircraft::horizons::Horizons;
use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::Receiver;
use crate::place::io::{DisplayCache, parse_ring_into_scene};
use crate::place::ring::{AircraftState, RunStats, build_place, emit_ring_update, read_outer_ring};
use crate::place::select::{PlaceLayer, select_place};
use crate::place::setup::{
    ClickSetup, classify_click_and_anchor, collect_ring_candidates, load_terrain_and_build_horizons,
};
use crate::release::{Release, RingFiles};
use crate::scene::Ground;
use crate::surroundings::SurroundingsArchives;
use crate::update::Update;
use physics::bound::receiver_bound;
use physics::doc29::atmosphere::PlaceAtmosphere;
use std::collections::HashMap;
use std::sync::OnceLock;
use tiles::geo::{LocalFrame, Mercator, TileId};
use tiles::sources::{Layer, Sources, display_fields};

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
    let click_r1_cell: OnceLock<RingFiles> = OnceLock::new();
    let anchor_r1_cell: OnceLock<RingFiles> = OnceLock::new();
    let setup = match classify_click_and_anchor(
        release,
        lat,
        lon,
        click_origin,
        options,
        started,
        &click_r1_cell,
        &anchor_r1_cell,
        emit,
    )? {
        ClickSetup::Answered => return Ok(()),
        ClickSetup::Resolved(resolved) => *resolved,
    };

    let mut stats = RunStats {
        reads: setup.reads,
        bytes: setup.bytes,
        read_seconds: setup.read_seconds,
        candidate_seconds: 0.0,
        evaluate_seconds: 0.0,
        started,
    };
    let ring1_files = setup.ring1_files;
    let most_ground_rings = setup.most_ground_rings;
    let most_aircraft_rings = setup.most_aircraft_rings;
    let outer_rings: Vec<OnceLock<RingFiles>> = (0..=most_ground_rings.max(most_aircraft_rings))
        .map(|_| OnceLock::new())
        .collect();

    let mut ground = Ground::new(
        setup.frame,
        setup.centre,
        most_ground_rings,
        Some(release.year_root.clone()),
    );
    let mut obstacles = setup.obstacles;
    let mut roll_atmospheres: HashMap<tiles::square::Square, PlaceAtmosphere> = HashMap::new();
    let mut rolls_read = Vec::new();
    let mut attributes = Attributes::default();

    let c1_started = std::time::Instant::now();
    let (ring1_sources, ring1_ac) = parse_ring_into_scene(
        release,
        ring1_files,
        true,
        !setup.ring1_obstacles_parsed,
        &mut ground,
        &mut obstacles,
        &mut roll_atmospheres,
        &mut rolls_read,
    )?;
    let mut terrain_rings = 1u32;

    let setup_for_place = crate::place::setup::ResolvedRing1 {
        obstacles: crate::obstacles::Scene::new(setup.frame),
        ..setup
    };
    let Some(place) = build_place(
        lat,
        lon,
        click_origin,
        setup_for_place,
        options,
        &ground,
        &mut obstacles,
        (stats.reads, stats.bytes, stats.read_seconds, stats.started),
        emit,
    )?
    else {
        return Ok(());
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
    let total_rings = ground_rings.max(aircraft_rings);

    let mut layers: Vec<PlaceLayer> = Layer::ALL
        .iter()
        .map(|&l| PlaceLayer::new(l, rx_count))
        .collect();
    let mut kept_source_candidates: Vec<Candidate> = Vec::new();
    let mut cache = DisplayCache::empty(total_rings as usize + 1);
    collect_ring_candidates(
        &place,
        &collect_gain,
        &options.source,
        1,
        &ring1_sources,
        &mut attributes,
        &mut layers,
        &obstacles,
        &mut kept_source_candidates,
    )?;
    cache.set_ring(1, ring1_files.tiles.len(), ring1_sources);
    stats.candidate_seconds += c1_started.elapsed().as_secs_f64();

    let eval_start_1 = std::time::Instant::now();
    let (aircraft_events, ev_reads, ev_bytes) =
        crate::aircraft::events::events_at(&release.year_root, place.anchor)?;
    stats.reads += ev_reads;
    stats.bytes += ev_bytes;

    let anchor_altitude_m = if place.is_outdoor() {
        place.receivers[0].altitude_m
    } else {
        ground.at([0.0, 0.0])?.height_m + RECEIVER_HEIGHT_M
    };
    let anchor_aircraft_rx = AircraftReceiver {
        position: [0.0, 0.0],
        altitude_m: anchor_altitude_m,
    };
    let aircraft_receivers: Vec<AircraftReceiver> = place
        .receivers
        .iter()
        .map(|r| AircraftReceiver {
            position: r.position,
            altitude_m: r.altitude_m,
        })
        .collect();
    let receiver_weights: Vec<f64> = place.receivers.iter().map(|r| r.weight).collect();
    let mut aircraft = AircraftState::new(rx_count, &place.weather.alpha_db_per_km);
    // Outdoor clicks keep eager terrain + horizon build (unchanged reads/bytes); buildings build
    // horizons lazily on the first ring carrying aircraft tiles or runway rolls.
    let mut built_horizons: Option<(Vec<Horizons>, Option<Horizons>)> = if place.is_outdoor() {
        Some(load_terrain_and_build_horizons(
            release,
            &place,
            anchor_altitude_m,
            most_ground_rings,
            &mut terrain_rings,
            &mut ground,
            &obstacles,
            &mut stats.reads,
            &mut stats.bytes,
            &mut stats.read_seconds,
            &mut stats.evaluate_seconds,
        )?)
    } else {
        None
    };

    let mut pending_ac_tiles = Some(ring1_ac);
    for ring in 1..=total_rings {
        let eval_started = if ring == 1 {
            eval_start_1
        } else {
            let (files, reads_terrain, reads_ground) = read_outer_ring(
                release,
                &place,
                ring,
                ground_rings,
                aircraft_rings,
                terrain_rings,
            )?;
            let cell = &outer_rings[ring as usize];
            let _ = cell.set(files);
            let read = cell.get().expect("ring just read");
            stats.reads += read.tile_count;
            stats.bytes += read.bytes;
            stats.read_seconds += read.read_seconds;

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
            collect_ring_candidates(
                &place,
                &collect_gain,
                &options.source,
                ring,
                &ring_sources,
                &mut attributes,
                &mut layers,
                &obstacles,
                &mut kept_source_candidates,
            )?;
            cache.set_ring(ring as usize, read.tiles.len(), ring_sources);
            pending_ac_tiles = Some(ring_ac);
            stats.candidate_seconds += cs.elapsed().as_secs_f64();
            std::time::Instant::now()
        };

        let ring_ac_tiles = pending_ac_tiles.take().unwrap_or_default();
        let rolls_slice = if ring >= ground_rings && !rolls_read.is_empty() {
            std::mem::take(&mut rolls_read)
        } else {
            Vec::new()
        };
        if !ring_ac_tiles.is_empty() || !rolls_slice.is_empty() {
            let (horizons, anchor_horizons) = match &built_horizons {
                Some(pair) => pair,
                None => {
                    let built = load_terrain_and_build_horizons(
                        release,
                        &place,
                        anchor_altitude_m,
                        most_ground_rings,
                        &mut terrain_rings,
                        &mut ground,
                        &obstacles,
                        &mut stats.reads,
                        &mut stats.bytes,
                        &mut stats.read_seconds,
                        &mut stats.evaluate_seconds,
                    )?;
                    built_horizons.insert(built)
                }
            };
            let anchor_h = anchor_horizons.as_ref().unwrap_or(&horizons[0]);
            aircraft.evaluate_ring(
                &ring_ac_tiles,
                &rolls_slice,
                &place,
                &aircraft_receivers,
                &receiver_weights,
                horizons,
                (anchor_aircraft_rx, anchor_h),
                options.exact,
                place.ring_seed(lat, lon, ring),
                &mut layers[Layer::Aircraft as usize],
            );
        }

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

        if !options.source.is_empty() && place.is_outdoor() {
            for layer in &mut layers {
                let (asked, rest): (Vec<Candidate>, Vec<Candidate>) =
                    std::mem::take(&mut layer.pending)
                        .into_iter()
                        .partition(|c| options.source.contains(&c.group_key));
                layer.pending = rest;
                if !asked.is_empty() {
                    layer.receivers[0].evaluate_kept(asked, &eval_receivers[0], &attributes)?;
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
        stats.evaluate_seconds += eval_started.elapsed().as_secs_f64();

        emit_ring_update(
            release,
            lat,
            lon,
            ring,
            ring == total_rings,
            &place,
            anchor_altitude_m,
            aircraft_events,
            options,
            &mut layers,
            &eval_receivers,
            &kept_source_candidates,
            &aircraft,
            &attributes,
            &cache,
            ring1_files,
            &outer_rings,
            &ground,
            &obstacles,
            &mut stats,
            emit,
        )?;
    }
    Ok(())
}
