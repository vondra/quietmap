//! Stateful progressive ring loop (`PlaceRun`) for one resolved outdoor or building place.

use crate::aircraft::RingTile;
use crate::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver};
use crate::aircraft::horizons::Horizons;
use crate::aircraft::rolls::HeardPath;
use crate::answer::{Options, RECEIVER_HEIGHT_M};
use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::Receiver;
use crate::obstacles::Scene;
use crate::place::Place;
use crate::place::io::{DisplayCache, parse_ring_into_scene};
use crate::place::reduce::{finalize_place, partial_place};
use crate::place::ring::{AircraftState, RunStats, build_place, read_outer_ring};
use crate::place::rows::{attach_row_lines, evaluate_opened_source};
use crate::place::select::{PlaceLayer, select_place};
use crate::place::setup::{
    ResolvedRing1, collect_ring_candidates, compute_surroundings, load_terrain_and_build_horizons,
};
use crate::release::{Release, RingFiles};
use crate::scene::Ground;
use crate::update::{Statistics, Update};
use physics::bound::{ReceiverBound, receiver_bound};
use physics::doc29::atmosphere::PlaceAtmosphere;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;
use tiles::aircraft_events::EventCell;
use tiles::geo::Mercator;
use tiles::sources::Layer;

/// Stateful progressive ring loop for one resolved place.
pub(crate) struct PlaceRun<'a> {
    release: &'a Release,
    lat: f64,
    lon: f64,
    options: &'a Options,
    place: Place,
    anchor_altitude_m: f64,
    anchor_aircraft_rx: AircraftReceiver,
    aircraft_receivers: Vec<AircraftReceiver>,
    receiver_weights: Vec<f64>,
    aircraft_events: EventCell,
    collect_gain: ReceiverBound,
    most_ground_rings: u32,
    ground_rings: u32,
    aircraft_rings: u32,
    total_rings: u32,
    terrain_rings: u32,
    ground: Ground,
    obstacles: Scene<'a>,
    roll_atmospheres: HashMap<tiles::square::Square, PlaceAtmosphere>,
    rolls_read: Vec<HeardPath>,
    attributes: Attributes,
    layers: Vec<PlaceLayer>,
    kept_source_candidates: Vec<Candidate>,
    cache: DisplayCache<'a>,
    aircraft: AircraftState,
    built_horizons: Option<(Vec<Horizons>, Option<Horizons>)>,
    ring1_files: &'a RingFiles,
    outer_rings: &'a [OnceLock<RingFiles>],
    pending_ac_tiles: Option<Vec<RingTile<'a>>>,
    eval_start_1: Instant,
    stats: RunStats,
}

impl<'a> PlaceRun<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn init(
        release: &'a Release,
        lat: f64,
        lon: f64,
        click_origin: Mercator,
        setup: ResolvedRing1<'a>,
        options: &'a Options,
        started: Instant,
        outer_rings: &'a [OnceLock<RingFiles>],
        emit: &mut dyn FnMut(&Update) -> Result<(), String>,
    ) -> Result<Option<Self>, String> {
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
        let mut ground = Ground::new(
            setup.frame,
            setup.centre,
            most_ground_rings,
            Some(release.year_root.clone()),
        );
        let mut obstacles = setup.obstacles;
        let mut roll_atmospheres = HashMap::new();
        let mut rolls_read = Vec::new();
        let mut attributes = Attributes::default();

        let c1_started = Instant::now();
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

        let setup_for_place = ResolvedRing1 {
            obstacles: Scene::new(setup.frame),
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
            return Ok(None);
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
        let mut kept_source_candidates = Vec::new();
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

        let eval_start_1 = Instant::now();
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
        let aircraft = AircraftState::new(rx_count, &place.weather.alpha_db_per_km);
        // Outdoor clicks keep eager terrain + horizon build (unchanged reads/bytes); buildings
        // build horizons lazily on the first ring carrying aircraft tiles or runway rolls.
        let built_horizons = if place.is_outdoor() {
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

        Ok(Some(Self {
            release,
            lat,
            lon,
            options,
            place,
            anchor_altitude_m,
            anchor_aircraft_rx,
            aircraft_receivers,
            receiver_weights,
            aircraft_events,
            collect_gain,
            most_ground_rings,
            ground_rings,
            aircraft_rings,
            total_rings,
            terrain_rings,
            ground,
            obstacles,
            roll_atmospheres,
            rolls_read,
            attributes,
            layers,
            kept_source_candidates,
            cache,
            aircraft,
            built_horizons,
            ring1_files,
            outer_rings,
            pending_ac_tiles: Some(ring1_ac),
            eval_start_1,
            stats,
        }))
    }

    pub(crate) fn execute(
        &mut self,
        emit: &mut dyn FnMut(&Update) -> Result<(), String>,
    ) -> Result<(), String> {
        for ring in 1..=self.total_rings {
            let eval_started = if ring == 1 {
                self.eval_start_1
            } else {
                self.read_and_parse_outer_ring(ring)?;
                Instant::now()
            };
            self.evaluate_ring(ring, eval_started)?;
            self.emit_update(ring, emit)?;
        }
        Ok(())
    }

    fn build_eval_receivers<'s>(
        place: &Place,
        ground: &'s Ground,
        obstacles: &'s Scene<'a>,
    ) -> Vec<Receiver<'s, 'a>> {
        place
            .receivers
            .iter()
            .map(|r| Receiver {
                ground,
                obstacles,
                position: r.position,
                altitude_m: r.altitude_m,
                weather: place.weather,
                reflection_db: r.reflection_db,
                own_footprint: 0,
            })
            .collect()
    }

    fn read_and_parse_outer_ring(&mut self, ring: u32) -> Result<(), String> {
        let (files, reads_terrain, reads_ground) = read_outer_ring(
            self.release,
            &self.place,
            ring,
            self.ground_rings,
            self.aircraft_rings,
            self.terrain_rings,
        )?;
        let cell = &self.outer_rings[ring as usize];
        let _ = cell.set(files);
        let read = cell.get().expect("ring just read");
        self.stats.reads += read.tile_count;
        self.stats.bytes += read.bytes;
        self.stats.read_seconds += read.read_seconds;

        let cs = Instant::now();
        let (ring_sources, ring_ac) = parse_ring_into_scene(
            self.release,
            read,
            reads_terrain,
            reads_ground,
            &mut self.ground,
            &mut self.obstacles,
            &mut self.roll_atmospheres,
            &mut self.rolls_read,
        )?;
        if reads_terrain {
            self.terrain_rings = ring;
        }
        collect_ring_candidates(
            &self.place,
            &self.collect_gain,
            &self.options.source,
            ring,
            &ring_sources,
            &mut self.attributes,
            &mut self.layers,
            &self.obstacles,
            &mut self.kept_source_candidates,
        )?;
        self.cache
            .set_ring(ring as usize, read.tiles.len(), ring_sources);
        self.pending_ac_tiles = Some(ring_ac);
        self.stats.candidate_seconds += cs.elapsed().as_secs_f64();
        Ok(())
    }

    fn evaluate_ring(&mut self, ring: u32, eval_started: Instant) -> Result<(), String> {
        let ring_ac_tiles = self.pending_ac_tiles.take().unwrap_or_default();
        let rolls_slice = if ring >= self.ground_rings && !self.rolls_read.is_empty() {
            std::mem::take(&mut self.rolls_read)
        } else {
            Vec::new()
        };
        if !ring_ac_tiles.is_empty() || !rolls_slice.is_empty() {
            let (horizons, anchor_horizons) = match &self.built_horizons {
                Some(pair) => pair,
                None => {
                    let built = load_terrain_and_build_horizons(
                        self.release,
                        &self.place,
                        self.anchor_altitude_m,
                        self.most_ground_rings,
                        &mut self.terrain_rings,
                        &mut self.ground,
                        &self.obstacles,
                        &mut self.stats.reads,
                        &mut self.stats.bytes,
                        &mut self.stats.read_seconds,
                        &mut self.stats.evaluate_seconds,
                    )?;
                    self.built_horizons.insert(built)
                }
            };
            let anchor_h = anchor_horizons.as_ref().unwrap_or(&horizons[0]);
            self.aircraft.evaluate_ring(
                &ring_ac_tiles,
                &rolls_slice,
                &self.place,
                &self.aircraft_receivers,
                &self.receiver_weights,
                horizons,
                (self.anchor_aircraft_rx, anchor_h),
                self.options.exact,
                self.place.ring_seed(self.lat, self.lon, ring),
                &mut self.layers[Layer::Aircraft as usize],
            );
        }

        let eval_receivers = Self::build_eval_receivers(&self.place, &self.ground, &self.obstacles);
        if !self.options.source.is_empty() && self.place.is_outdoor() {
            for layer in &mut self.layers {
                let (asked, rest): (Vec<Candidate>, Vec<Candidate>) =
                    std::mem::take(&mut layer.pending)
                        .into_iter()
                        .partition(|c| self.options.source.contains(&c.group_key));
                layer.pending = rest;
                if !asked.is_empty() {
                    layer.receivers[0].evaluate_kept(
                        asked,
                        &eval_receivers[0],
                        &self.attributes,
                    )?;
                }
            }
        }

        select_place(
            &mut self.layers,
            &self.place,
            &eval_receivers,
            &self.attributes,
            self.options.exact,
            self.place.ring_seed(self.lat, self.lon, ring),
        )?;
        self.stats.evaluate_seconds += eval_started.elapsed().as_secs_f64();
        Ok(())
    }

    fn emit_update(
        &mut self,
        ring: u32,
        emit: &mut dyn FnMut(&Update) -> Result<(), String>,
    ) -> Result<(), String> {
        let last_ring = ring == self.total_rings;
        let eval_receivers = Self::build_eval_receivers(&self.place, &self.ground, &self.obstacles);
        let (pieces, arrival) = if last_ring && !self.options.source.is_empty() {
            evaluate_opened_source(
                &mut self.layers,
                &self.place,
                &eval_receivers,
                &self.kept_source_candidates,
                &self.options.source,
                self.options.piece,
                &self.attributes,
            )?
        } else {
            (Vec::new(), None)
        };

        let mut listed_flights = self.aircraft.flights.loudest();
        let (mut out, surroundings_out) = if !last_ring {
            (partial_place(&self.layers, &self.place), None)
        } else {
            let mut fin = finalize_place(
                &mut self.layers,
                &self.place,
                &eval_receivers,
                &listed_flights,
                &self.aircraft.energy,
                &self.aircraft.passes,
                &self.aircraft.kinds,
                &self.attributes,
                &self.cache,
                self.options.exact,
                self.place.ring_seed(self.lat, self.lon, ring),
            )?;
            let run_surroundings = || {
                compute_surroundings(
                    &self.place.frame,
                    &self.obstacles,
                    self.place.building.as_ref().map(|b| &b.footprint),
                    self.options.surroundings.as_ref(),
                )
            };
            let surroundings = if self.options.source.is_empty() {
                let track_started = Instant::now();
                let mut read_rings: Vec<&RingFiles> = vec![self.ring1_files];
                read_rings.extend(self.outer_rings.iter().filter_map(OnceLock::get));
                let ((lines_res, tracks_res), surroundings) = rayon::join(
                    || {
                        rayon::join(
                            || {
                                attach_row_lines(
                                    &mut fin.rows,
                                    &read_rings,
                                    &self.place,
                                    &self.obstacles,
                                )
                            },
                            || {
                                crate::aircraft::tracks::attach(
                                    &self.release.year_root,
                                    &mut listed_flights,
                                    [self.place.anchor_lat, self.place.anchor_lon],
                                )
                            },
                        )
                    },
                    run_surroundings,
                );
                lines_res?;
                let (track_files, track_bytes) = tracks_res?;
                self.stats.reads += track_files;
                self.stats.bytes += track_bytes;
                self.stats.read_seconds += track_started.elapsed().as_secs_f64();
                surroundings
            } else {
                run_surroundings()
            };
            (fin, surroundings)
        };

        let display_record = |display, layer| self.cache.record(display, layer);
        let (fine_tiles, fine_bytes) = self.ground.fine_read();
        let update = Update {
            partial: !last_ring,
            percentiles: out.percentiles,
            loudness: out.loudness,
            rest_share: out.rest_share,
            aircraft_kinds: out.aircraft_kinds,
            aircraft_events: Some(self.aircraft_events),
            lat: self.lat,
            lon: self.lon,
            frame: self.place.frame,
            receiver_altitude_m: self.anchor_altitude_m,
            reflection_db: if self.place.is_outdoor() {
                self.place.receivers[0].reflection_db
            } else {
                0.0
            },
            weather: last_ring.then_some(self.place.weather),
            building: self.place.building.as_ref().map(|b| b.click),
            surroundings: surroundings_out,
            layers: std::mem::take(&mut out.layers),
            rows: std::mem::take(&mut out.rows),
            flights: listed_flights,
            unmodelled: &self.place.unmodelled,
            pieces,
            arrival,
            statistics: Statistics {
                rings_read: ring,
                reads: self.stats.reads + fine_tiles as usize,
                bytes: self.stats.bytes + fine_bytes,
                read_seconds: self.stats.read_seconds,
                candidate_seconds: self.stats.candidate_seconds,
                evaluate_seconds: self.stats.evaluate_seconds,
                elapsed_seconds: self.stats.started.elapsed().as_secs_f64(),
            },
            display_record: &display_record,
        };
        emit(&update)
    }
}
