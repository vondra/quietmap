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
use crate::place::ring::{AircraftState, build_place, read_outer_ring};
use crate::place::select::{PlaceLayer, select_place};
use crate::place::setup::{
    ResolvedRing1, collect_ring_candidates, load_terrain_and_build_horizons,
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

/// What a click has read and how long its steps took, emitted in `Update::statistics`.
#[derive(Clone, Copy)]
pub(crate) struct RunStats {
    pub reads: usize,
    pub bytes: u64,
    pub read_seconds: f64,
    pub candidate_seconds: f64,
    pub evaluate_seconds: f64,
    pub started: Instant,
}

impl RunStats {
    /// Nothing read yet of a click started at `started`.
    pub fn new(started: Instant) -> Self {
        RunStats {
            reads: 0,
            bytes: 0,
            read_seconds: 0.0,
            candidate_seconds: 0.0,
            evaluate_seconds: 0.0,
            started,
        }
    }

    /// Counts a read: its payloads, their bytes and its time.
    pub fn add(&mut self, reads: usize, bytes: u64, seconds: f64) {
        self.reads += reads;
        self.bytes += bytes;
        self.read_seconds += seconds;
    }

    /// Counts what `files` read: the files holding something, their bytes and the read's time.
    pub fn add_read(&mut self, files: &RingFiles) {
        self.add(files.tile_count, files.bytes, files.read_seconds);
    }

    /// The statistics of an update after `rings_read` rings.
    pub fn statistics(&self, rings_read: u32) -> Statistics {
        Statistics {
            rings_read,
            reads: self.reads,
            bytes: self.bytes,
            read_seconds: self.read_seconds,
            candidate_seconds: self.candidate_seconds,
            evaluate_seconds: self.evaluate_seconds,
            elapsed_seconds: self.started.elapsed().as_secs_f64(),
        }
    }
}

/// Stateful progressive ring loop for one resolved place.
pub(crate) struct PlaceRun<'a> {
    pub(super) release: &'a Release,
    pub(super) lat: f64,
    pub(super) lon: f64,
    pub(super) options: &'a Options,
    pub(super) place: Place,
    pub(super) anchor_altitude_m: f64,
    anchor_aircraft_rx: AircraftReceiver,
    aircraft_receivers: Vec<AircraftReceiver>,
    receiver_weights: Vec<f64>,
    pub(super) aircraft_events: EventCell,
    collect_gain: ReceiverBound,
    most_ground_rings: u32,
    ground_rings: u32,
    aircraft_rings: u32,
    pub(super) total_rings: u32,
    terrain_rings: u32,
    pub(super) ground: Ground,
    pub(super) obstacles: Scene<'a>,
    roll_atmospheres: HashMap<tiles::square::Square, PlaceAtmosphere>,
    rolls_read: Vec<HeardPath>,
    pub(super) attributes: Attributes,
    pub(super) layers: Vec<PlaceLayer>,
    pub(super) kept_source_candidates: Vec<Candidate>,
    pub(super) cache: DisplayCache<'a>,
    pub(super) aircraft: AircraftState,
    built_horizons: Option<(Vec<Horizons>, Option<Horizons>)>,
    outer_rings: &'a [OnceLock<RingFiles>],
    pending_ac_tiles: Option<Vec<RingTile<'a>>>,
    eval_start_1: Instant,
    pub(super) stats: RunStats,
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
        outer_rings: &'a [OnceLock<RingFiles>],
        emit: &mut dyn FnMut(&Update) -> Result<(), String>,
    ) -> Result<Option<Self>, String> {
        let mut stats = setup.stats;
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
        stats.add(ev_reads, ev_bytes, 0.0);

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
                &mut stats,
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

    pub(super) fn build_eval_receivers<'s>(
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
        self.stats.add_read(read);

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
                        &mut self.stats,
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
                self.place.ring_seed(ring),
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
            self.place.ring_seed(ring),
        )?;
        self.stats.evaluate_seconds += eval_started.elapsed().as_secs_f64();
        Ok(())
    }
}
