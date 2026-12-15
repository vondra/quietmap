//! Per-ring aircraft state accumulation, outer-ring tile reading and post-ring-1 place
//! construction shared by `place::run::PlaceRun`.

use crate::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver, FLIGHT_KINDS};
use crate::aircraft::flights::FlightTotals;
use crate::aircraft::horizons::Horizons;
use crate::aircraft::place::evaluate_ring_aircraft;
use crate::aircraft::rolls::{HeardPath, ROLL_REACH_M, RollSums, roll_sums};
use crate::aircraft::{FlightPasses, RingTile, reads_fine_boxes};
use crate::answer::Options;
use crate::candidates::GROUND_REACH_M;
use crate::obstacles::Scene;
use crate::place::select::PlaceLayer;
use crate::place::setup::{ResolvedRing1, compute_surroundings};
use crate::place::{Place, building_anchor};
use crate::release::{Release, RingFiles};
use crate::scene::Ground;
use crate::selection::LayerSelection;
use crate::update::{Update, empty_answer};
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::time::Instant;
use tiles::Kind;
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
        for (dst_var, val) in aircraft_layer
            .flight_variance
            .iter_mut()
            .zip(sample_variance)
        {
            *dst_var += val;
        }
        let mut ring_heard_max = 0usize;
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
            ring_heard_max = ring_heard_max.max(count);
            aircraft_layer.receivers[rx].evaluated += count;
            aircraft_layer.receivers[rx].covered += count;
        }
        aircraft_layer.candidates_seen += ring_heard_max;
        aircraft_layer.evaluated_pairs = aircraft_layer.receivers.iter().map(|r| r.evaluated).sum();
    }
}

/// Counters updated across rings and emitted inside `Update::statistics`.
pub(crate) struct RunStats {
    pub reads: usize,
    pub bytes: u64,
    pub read_seconds: f64,
    pub candidate_seconds: f64,
    pub evaluate_seconds: f64,
    pub started: Instant,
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
    // A metre for a source's, a box centroid's or a roll start's rounding to tile steps. The
    // builder cuts every flight segment at the z12 tile edges before it cuts it into box pieces
    // (build/src/boxes/place.rs `cut_into_pieces`), so a box's centroid, its pieces' weighted
    // middle, lies in its own tile: a tile further away than the reach holds none in it.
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
    io: (usize, u64, f64, Instant),
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<Option<Place>, String> {
    if let Some((anchor, exterior_seed, footprint_id)) = setup.anchor_info {
        // The exterior chosen in the click's frame, found again by its record and seed: the choice
        // made again in the anchor's frame could fall a hair the other way (an address 1 m off a wall).
        let footprint = (obstacles
            .building_parts(footprint_id)
            .into_vec()
            .into_iter())
        .find(|part| building_anchor(&setup.frame, part) == Some((anchor, exterior_seed)))
        .ok_or("building disappeared after exterior re-anchoring")?;
        let building_place = Place::building(
            anchor,
            exterior_seed,
            setup.frame,
            setup.centre,
            setup.weather,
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
                (building.click, &building.footprint),
                &empty_selections,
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
            ground,
            obstacles,
        )?))
    }
}
