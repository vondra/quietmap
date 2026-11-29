//! A clicked place: one outdoor receiver of weight 1, or every exposed façade receiver of an
//! enclosing building anchored to its physical exterior on the global step lattice.

pub(crate) mod alone;
pub(crate) mod census;
pub(crate) mod complete_wall;
pub(crate) mod emit;
pub(crate) mod io;
pub(crate) mod outdoor;
pub(crate) mod percentiles;
pub(crate) mod pilot;
pub(crate) mod queue;
pub(crate) mod reduce;
pub(crate) mod ring;
pub(crate) mod rows;
pub(crate) mod run;
pub(crate) mod sample;
pub(crate) mod select;
pub(crate) mod setup;
pub(crate) mod stratify;
pub(crate) mod stratify_plan;
pub(crate) mod wall_pilot;
pub(crate) mod wall_tail;
pub(crate) mod walls;

use crate::aircraft::boxes::AIRCRAFT_REACH_M;
use crate::answer::{RECEIVER_HEIGHT_M, rings_needed};
use crate::building::{BuildingClick, Facade};
use crate::candidates::GROUND_REACH_M;
use crate::obstacles::{Footprint, Scene, exterior_anchor_and_seed};
use crate::scene::Ground;
use physics::weather::PlaceWeather;
use tiles::geo::{LocalFrame, Mercator, TileId};

/// One receiver of a place with its normalised length weight (`weights` sum to 1).
#[derive(Clone, Copy)]
pub(crate) struct PlaceReceiver {
    pub position: [f64; 2],
    pub altitude_m: f64,
    pub reflection_db: f64,
    pub weight: f64,
    pub facade: Option<Facade>,
}

/// Building-specific metadata kept on a place whose click landed inside a footprint.
pub(crate) struct BuildingPlace {
    pub click: BuildingClick,
    pub footprint: Footprint,
    pub exterior_seed: u64,
}

/// The resolved place after ring 1: either a single outdoor receiver or an exterior-anchored
/// building with all exposed façade receivers.
pub(crate) struct Place {
    pub frame: LocalFrame,
    pub centre: TileId,
    pub anchor: Mercator,
    pub anchor_lat: f64,
    pub anchor_lon: f64,
    pub weather: PlaceWeather,
    pub unmodelled: Vec<tiles::unmodelled::NearbySite>,
    pub receivers: Vec<PlaceReceiver>,
    pub rx_low: [f64; 2],
    pub rx_high: [f64; 2],
    pub building: Option<BuildingPlace>,
}

impl Place {
    /// True for an ordinary outdoor click (no enclosing building).
    pub fn is_outdoor(&self) -> bool {
        self.building.is_none()
    }

    /// Reproducible sampling seed for `ring` (click-based outdoors, exterior-based indoors).
    pub fn ring_seed(&self, lat: f64, lon: f64, ring: u32) -> u64 {
        let base = match &self.building {
            Some(b) => b.exterior_seed,
            None => lat.to_bits() ^ lon.to_bits().rotate_left(32),
        };
        base ^ u64::from(ring)
    }

    /// Minimum horizontal distance (m) from `tile` to the receiver bounding box.
    pub fn tile_gap_m(&self, tile: TileId) -> f64 {
        if self.is_outdoor() {
            return self.frame.tile_gap_m(tile, self.receivers[0].position);
        }
        let nw = self.frame.to_metres(Mercator {
            x: f64::from(tile.x),
            y: f64::from(tile.y),
        });
        let se = self.frame.to_metres(Mercator {
            x: f64::from(tile.x + 1),
            y: f64::from(tile.y + 1),
        });
        let t_low = [nw[0].min(se[0]), nw[1].min(se[1])];
        let t_high = [nw[0].max(se[0]), nw[1].max(se[1])];
        let gap = |axis: usize| {
            (self.rx_low[axis] - t_high[axis])
                .max(t_low[axis] - self.rx_high[axis])
                .max(0.0)
        };
        gap(0).hypot(gap(1))
    }

    /// Rings needed around `self.centre` so every receiver reaches `reach_m`.
    pub fn rings_needed(&self, reach_m: f64) -> u32 {
        if self.is_outdoor() {
            return rings_needed(
                &self.frame,
                self.centre,
                self.receivers[0].position,
                reach_m,
            );
        }
        let corners = [
            [self.rx_low[0], self.rx_low[1]],
            [self.rx_low[0], self.rx_high[1]],
            [self.rx_high[0], self.rx_low[1]],
            [self.rx_high[0], self.rx_high[1]],
        ];
        corners
            .into_iter()
            .map(|corner| rings_needed(&self.frame, self.centre, corner, reach_m))
            .max()
            .unwrap_or(1)
    }

    /// Maximum distance of any receiver from the place frame origin (m).
    pub fn receiver_radius_m(&self) -> f64 {
        self.receivers
            .iter()
            .map(|r| r.position[0].hypot(r.position[1]))
            .fold(0.0, f64::max)
    }

    /// Builds an outdoor single-receiver place at `[0.0, 0.0]`.
    #[allow(clippy::too_many_arguments)]
    pub fn outdoor(
        origin: Mercator,
        lat: f64,
        lon: f64,
        frame: LocalFrame,
        centre: TileId,
        weather: PlaceWeather,
        unmodelled: Vec<tiles::unmodelled::NearbySite>,
        ground: &Ground,
        obstacles: &mut Scene<'_>,
    ) -> Result<Self, String> {
        obstacles.prepare_reflection_coverage([0.0, 0.0], [0.0, 0.0])?;
        let receiver = PlaceReceiver {
            position: [0.0, 0.0],
            altitude_m: ground.at([0.0, 0.0])?.height_m + RECEIVER_HEIGHT_M,
            reflection_db: obstacles.reflection_db([0.0, 0.0], None)?,
            weight: 1.0,
            facade: None,
        };
        Ok(Self {
            frame,
            centre,
            anchor: origin,
            anchor_lat: lat,
            anchor_lon: lon,
            weather,
            unmodelled,
            receivers: vec![receiver],
            rx_low: [0.0, 0.0],
            rx_high: [0.0, 0.0],
            building: None,
        })
    }

    /// Builds an exterior-anchored building place from its exposed façade receivers.
    #[allow(clippy::too_many_arguments)]
    pub fn building(
        anchor: Mercator,
        exterior_seed: u64,
        frame: LocalFrame,
        centre: TileId,
        weather: PlaceWeather,
        unmodelled: Vec<tiles::unmodelled::NearbySite>,
        footprint: Footprint,
        ground: &Ground,
        obstacles: &mut Scene<'_>,
    ) -> Result<Self, String> {
        let (anchor_lat, anchor_lon) = anchor.to_degrees();
        let facade_receivers = obstacles.facade_receivers(&footprint)?;
        let click = BuildingClick {
            footprint_id: footprint.id,
            height_m: footprint.height_m,
            receivers: facade_receivers.len(),
        };
        if facade_receivers.is_empty() {
            return Ok(Self {
                frame,
                centre,
                anchor,
                anchor_lat,
                anchor_lon,
                weather,
                unmodelled,
                receivers: Vec::new(),
                rx_low: [0.0, 0.0],
                rx_high: [0.0, 0.0],
                building: Some(BuildingPlace {
                    click,
                    footprint,
                    exterior_seed,
                }),
            });
        }
        // Include the exterior anchor at `[0.0, 0.0]` so terrain horizons and flight searches
        // evaluated at the anchor never fall outside the tiles loaded for exposed façades.
        let (mut rx_low, mut rx_high) = ([0.0f64, 0.0], [0.0f64, 0.0]);
        for r in &facade_receivers {
            for axis in 0..2 {
                rx_low[axis] = rx_low[axis].min(r.position[axis]);
                rx_high[axis] = rx_high[axis].max(r.position[axis]);
            }
        }
        obstacles.prepare_reflection_coverage(rx_low, rx_high)?;
        let total_weight: f64 = facade_receivers.iter().map(|r| r.segment_m).sum();
        let receivers: Vec<PlaceReceiver> = facade_receivers
            .iter()
            .enumerate()
            .map(|(index, r)| -> Result<PlaceReceiver, String> {
                let altitude_m = ground.at(r.position)?.height_m + RECEIVER_HEIGHT_M;
                let reflection_db = obstacles.reflection_db(r.position, Some(footprint.id))?;
                Ok(PlaceReceiver {
                    position: r.position,
                    altitude_m,
                    reflection_db,
                    weight: r.segment_m / total_weight,
                    facade: Some(Facade {
                        position: r.position,
                        outward_bearing_deg: r.outward_bearing_deg,
                        index,
                        altitude_m,
                        reflection_db,
                    }),
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            frame,
            centre,
            anchor,
            anchor_lat,
            anchor_lon,
            weather,
            unmodelled,
            receivers,
            rx_low,
            rx_high,
            building: Some(BuildingPlace {
                click,
                footprint,
                exterior_seed,
            }),
        })
    }
}

/// Computes the canonical exterior anchor and seed, returning `None` if the footprint has no rings.
pub(crate) fn building_anchor(
    frame: &LocalFrame,
    footprint: &Footprint,
) -> Option<(Mercator, u64)> {
    exterior_anchor_and_seed(frame, footprint)
}

/// Maximum number of rings a place may need for ground or aircraft around `centre`.
pub(crate) fn ring_capacity(frame: &LocalFrame, centre: TileId) -> (u32, u32) {
    let ground = rings_needed(frame, centre, [0.0, 0.0], GROUND_REACH_M) + 2;
    let aircraft = rings_needed(frame, centre, [0.0, 0.0], AIRCRAFT_REACH_M) + 2;
    (ground, aircraft)
}
