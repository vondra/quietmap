//! Per-ring aircraft state accumulation, outer ring reading and lazy building horizon building
//! extracted from `answer::answer` so the top-level ring loop stays concise and readable.

use crate::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver, FLIGHT_KINDS};
use crate::aircraft::flights::FlightTotals;
use crate::aircraft::horizons::Horizons;
use crate::aircraft::place::evaluate_ring_aircraft;
use crate::aircraft::rolls::{HeardPath, ROLL_REACH_M, RollSums, roll_sums};
use crate::aircraft::{FlightPasses, RingTile, reads_fine_boxes};
use crate::answer::Options;
use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::Receiver;
use crate::obstacles::Scene;
use crate::place::Place;
use crate::place::io::DisplayCache;
use crate::place::reduce::{finalize_place, partial_place};
use crate::place::rows::{attach_row_lines, evaluate_opened_source};
use crate::place::select::PlaceLayer;
use crate::place::setup::{ResolvedRing1, compute_surroundings};
use crate::release::{Release, RingFiles};
use crate::scene::Ground;
use crate::selection::LayerSelection;
use crate::update::{Statistics, Update, empty_answer};
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::sync::OnceLock;
use tiles::Kind;
use tiles::aircraft_events::EventCell;
use tiles::geo::{Mercator, TileId};
use tiles::sources::Layer;

/// Accumulated aircraft state across rings for every receiver of `place`.
pub(crate) struct AircraftState {
    pub flights: FlightTotals,
    pub energy: Vec<[f64; PERIODS]>,
    pub passes: Vec<FlightPasses>,
    pub kinds: Vec<[f64; FLIGHT_KINDS]>,
}

impl AircraftState {
    pub(crate) fn new(rx_count: usize, alpha_db_per_km: &[f64; physics::bands::BANDS]) -> Self {
        Self {
            flights: FlightTotals::default().in_atmosphere(alpha_db_per_km),
            energy: vec![[0.0; PERIODS]; rx_count],
            passes: vec![FlightPasses::default(); rx_count],
            kinds: vec![[0.0; FLIGHT_KINDS]; rx_count],
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn evaluate_ring(
        &mut self,
        ring_tiles: &[RingTile<'_>],
        rolls_slice: &[HeardPath],
        place: &Place,
        receivers: &[AircraftReceiver],
        weights: &[f64],
        horizons: &[Horizons],
        anchor: (AircraftReceiver, &Horizons),
        exact: bool,
        seed: u64,
        aircraft_layer: &mut PlaceLayer,
    ) {
        let (box_results, sample_variance) = evaluate_ring_aircraft(
            ring_tiles,
            &place.frame,
            receivers,
            weights,
            horizons,
            anchor,
            &mut self.flights,
            place.is_outdoor(),
            exact,
            seed,
        );
        let roll_results: Vec<RollSums> = if !rolls_slice.is_empty() {
            (0..receivers.len())
                .into_par_iter()
                .map(|rx| roll_sums(rolls_slice, &place.frame, receivers[rx], &horizons[rx]))
                .collect()
        } else {
            vec![RollSums::default(); receivers.len()]
        };
        for (dst_var, val) in aircraft_layer.mean_variance.iter_mut().zip(sample_variance) {
            *dst_var += val;
        }
        for (rx, (boxes, rolls)) in box_results.into_iter().zip(roll_results).enumerate() {
            for ((ac_e, fl_e), (box_e, roll_e)) in aircraft_layer.receivers[rx]
                .energy
                .iter_mut()
                .zip(self.energy[rx].iter_mut())
                .zip(boxes.energy.into_iter().zip(rolls.energy))
            {
                let heard = box_e + roll_e;
                *ac_e += heard;
                *fl_e += heard;
            }
            self.passes[rx].add(&boxes.passes);
            self.passes[rx].add(&rolls.passes);
            for (kind, (box_k, roll_k)) in self.kinds[rx]
                .iter_mut()
                .zip(boxes.kinds.into_iter().zip(rolls.kinds))
            {
                *kind += box_k + roll_k;
            }
            let count = boxes.heard + rolls.heard;
            aircraft_layer.receivers[rx].evaluated += count;
            aircraft_layer.receivers[rx].covered += count;
        }
        aircraft_layer.candidates_seen = aircraft_layer
            .receivers
            .iter()
            .map(|r| r.covered)
            .max()
            .unwrap_or(0);
        aircraft_layer.evaluated_pairs = aircraft_layer.receivers.iter().map(|r| r.evaluated).sum();
    }
}

/// Reads ring `ring > 1` tiles needed for ground and aircraft reaches.
pub(crate) fn read_outer_ring(
    release: &Release,
    place: &Place,
    ring: u32,
    ground_rings: u32,
    aircraft_rings: u32,
    terrain_rings: u32,
) -> Result<(RingFiles, bool, bool), String> {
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
    let files = RingFiles::read(release, tiles, kinds, |tile, kind| match kind {
        Kind::Sources => place.tile_gap_m(tile) <= GROUND_REACH_M + 1.0,
        Kind::Aircraft => fine(tile),
        Kind::AircraftFar => !fine(tile) && place.tile_gap_m(tile) <= AIRCRAFT_REACH_M + 1.0,
        Kind::AircraftRolls => place.tile_gap_m(tile) <= ROLL_REACH_M + 1.0,
        _ => true,
    })?;
    Ok((files, reads_terrain, reads_ground))
}

/// Builds the outdoor or building `Place` after ring 1 is parsed; returns `Ok(None)` if a
/// building has zero exposed receivers and its empty answer has already been emitted.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_place(
    lat: f64,
    lon: f64,
    click_origin: Mercator,
    setup: ResolvedRing1<'_>,
    options: &Options,
    ground: &Ground,
    obstacles: &mut Scene<'_>,
    io: (usize, u64, f64, std::time::Instant),
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<Option<Place>, String> {
    if let Some((anchor, exterior_seed)) = setup.anchor_info {
        let click_in_anchor = setup.frame.to_metres(click_origin);
        let footprint = obstacles
            .enclosing_building(click_in_anchor)?
            .ok_or("building disappeared after exterior re-anchoring")?;
        let building_place = Place::building(
            anchor,
            exterior_seed,
            setup.frame,
            setup.centre,
            setup.weather,
            setup.unmodelled,
            footprint,
            ground,
            obstacles,
        )?;
        if building_place.receivers.is_empty() {
            let building = building_place.building.as_ref().expect("building");
            let surroundings = compute_surroundings(
                &setup.frame,
                obstacles,
                Some(&building.footprint),
                options.surroundings.as_ref(),
            );
            let empty_selections: Vec<LayerSelection> =
                Layer::ALL.iter().map(|&l| LayerSelection::new(l)).collect();
            empty_answer(
                lat,
                lon,
                setup.frame,
                ground,
                building.click,
                &empty_selections,
                &building_place.unmodelled,
                surroundings,
                io,
                emit,
            )?;
            return Ok(None);
        }
        Ok(Some(building_place))
    } else {
        Ok(Some(Place::outdoor(
            click_origin,
            lat,
            lon,
            setup.frame,
            setup.centre,
            setup.weather,
            setup.unmodelled,
            ground,
            obstacles,
        )?))
    }
}

/// Counters updated across rings and emitted inside `Update::statistics`.
pub(crate) struct RunStats {
    pub reads: usize,
    pub bytes: u64,
    pub read_seconds: f64,
    pub candidate_seconds: f64,
    pub evaluate_seconds: f64,
    pub started: std::time::Instant,
}

/// Finalises (on `last_ring`) or summarises (on partial rings) and emits one ring `Update`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_ring_update(
    release: &Release,
    lat: f64,
    lon: f64,
    ring: u32,
    last_ring: bool,
    place: &Place,
    anchor_altitude_m: f64,
    aircraft_events: EventCell,
    options: &Options,
    layers: &mut [PlaceLayer],
    eval_receivers: &[Receiver<'_, '_>],
    kept_source_candidates: &[Candidate],
    aircraft: &AircraftState,
    attributes: &Attributes,
    cache: &DisplayCache<'_>,
    ring1_files: &RingFiles,
    outer_rings: &[OnceLock<RingFiles>],
    ground: &Ground,
    obstacles: &Scene<'_>,
    stats: &mut RunStats,
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<(), String> {
    let (pieces, arrival) = if last_ring && !options.source.is_empty() {
        evaluate_opened_source(
            layers,
            place,
            eval_receivers,
            kept_source_candidates,
            &options.source,
            options.piece,
            attributes,
        )?
    } else {
        (Vec::new(), None)
    };

    let mut listed_flights = aircraft.flights.loudest();
    let mut out = if !last_ring {
        partial_place(layers, place)
    } else {
        let mut fin = finalize_place(
            layers,
            place,
            eval_receivers,
            &listed_flights,
            &aircraft.energy,
            &aircraft.passes,
            &aircraft.kinds,
            attributes,
            cache,
            options.exact,
            place.ring_seed(lat, lon, ring),
        )?;
        if options.source.is_empty() {
            let track_started = std::time::Instant::now();
            let mut read_rings: Vec<&RingFiles> = vec![ring1_files];
            read_rings.extend(outer_rings.iter().filter_map(OnceLock::get));
            let (lines_res, tracks_res) = rayon::join(
                || attach_row_lines(&mut fin.rows, &read_rings, place, obstacles),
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
            stats.reads += track_files;
            stats.bytes += track_bytes;
            stats.read_seconds += track_started.elapsed().as_secs_f64();
        }
        fin
    };

    let surroundings_out = if last_ring {
        compute_surroundings(
            &place.frame,
            obstacles,
            place.building.as_ref().map(|b| &b.footprint),
            options.surroundings.as_ref(),
        )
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
        reflection_db: if place.is_outdoor() {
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
            reads: stats.reads + fine_tiles as usize,
            bytes: stats.bytes + fine_bytes,
            read_seconds: stats.read_seconds,
            candidate_seconds: stats.candidate_seconds,
            evaluate_seconds: stats.evaluate_seconds,
            elapsed_seconds: stats.started.elapsed().as_secs_f64(),
        },
        display_record: &display_record,
    };
    emit(&update)
}
