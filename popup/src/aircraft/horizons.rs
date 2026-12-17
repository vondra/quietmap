//! The receiver's horizons for aircraft screening (dev4 `horizon.rs`, `screening.rs`): per
//! direction sector and range band the steepest terrain and roof edge seen from the receiver, from
//! which an aircraft behind an edge loses its single-edge path-difference loss
//! (`physics::doc29::screening`). Built once per click, unquantized.

use crate::obstacles::Scene;
use crate::scene::Ground;
use physics::bands::energy;
use physics::doc29::screening::{
    ReceiverHorizons, SCREENING_CAP_DB, edge_loss_db, path_difference_loss_db,
};
use physics::ray::Crossing;
use std::f64::consts::TAU;
use std::sync::LazyLock;

mod range;
pub use range::RangeHorizons;

/// Terrain: 32 sectors of 11.25 deg; per sector the steepest edge within each of six range
/// bands, sampled at 48 points from 30 m to 8 km, growing geometrically (dev4).
pub const TERRAIN_SECTORS: usize = 32;
const TERRAIN_BAND_LIMITS_M: [f64; 6] = [500.0, 1_000.0, 2_000.0, 3_500.0, 5_500.0, 8_000.0];
/// Terrain must be read to this distance before any flight is screened.
pub const TERRAIN_REACH_M: f64 = TERRAIN_BAND_LIMITS_M[HORIZON_BANDS - 1];
const TERRAIN_SAMPLES: usize = 48;
const TERRAIN_FIRST_SAMPLE_M: f64 = 30.0;
/// Buildings: 256 sectors of 1.41 deg; bands doubling from 16 m to 512 m (dev4).
pub const BUILDING_SECTORS: usize = 256;
/// Range bands of each sector, terrain and buildings alike.
pub const HORIZON_BANDS: usize = 6;
/// Floats of the terrain horizon in [`Horizons::write_f32`]: the steepest tangent of all, then per
/// sector its steepest and each band's edge as range and tangent (NaN for an empty band).
pub const TERRAIN_HORIZON_FLOATS: usize = 1 + TERRAIN_SECTORS * (1 + 2 * HORIZON_BANDS);
/// Floats of both horizons in [`Horizons::write_f32`]: the terrain's, then the buildings' alike.
pub const HORIZON_FLOATS: usize =
    TERRAIN_HORIZON_FLOATS + 1 + BUILDING_SECTORS * (1 + 2 * HORIZON_BANDS);
const BUILDING_BAND_LIMITS_M: [f64; 6] = [16.0, 32.0, 64.0, 128.0, 256.0, 512.0];
/// A crossing at the receiver itself is its footprint's boundary, not an edge (dev4).
const BUILDING_NEAREST_EDGE_M: f64 = 0.01;
/// Path difference (m) safely above where `path_difference_loss_db` clamps to `SCREENING_CAP_DB`
/// (`3 + 29.2 * delta >= 3 * 10^1.8`, i.e. `delta >= 6.3797 m`).
const CAP_DELTA_M: f64 = 6.38;

static TERRAIN_DIRS: LazyLock<[[f64; 2]; TERRAIN_SECTORS]> =
    LazyLock::new(|| std::array::from_fn(|sector| sector_direction(sector, TERRAIN_SECTORS)));

static BUILDING_DIRS: LazyLock<[[f64; 2]; BUILDING_SECTORS]> =
    LazyLock::new(|| std::array::from_fn(|sector| sector_direction(sector, BUILDING_SECTORS)));

/// Terrain sample distances and bands computed with the exact `range_m *= growth` recurrence.
static TERRAIN_RANGES: LazyLock<[(f64, usize); TERRAIN_SAMPLES]> = LazyLock::new(|| {
    let growth =
        (TERRAIN_REACH_M / TERRAIN_FIRST_SAMPLE_M).powf(1.0 / (TERRAIN_SAMPLES - 1) as f64);
    let mut range_m = TERRAIN_FIRST_SAMPLE_M;
    std::array::from_fn(|_| {
        let entry = (range_m, band_of(range_m, &TERRAIN_BAND_LIMITS_M));
        range_m *= growth;
        entry
    })
});

/// The steepest edge of one band: range (m) and tangent of its elevation from the receiver.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Edge {
    range_m: f64,
    tangent: f64,
}

/// Per sector, the steepest edge of each band (`None`: the band holds nothing sampled), and the
/// steepest tangent of each sector and of all: a point seen above it is screened by nothing.
#[derive(Debug, Clone, PartialEq)]
struct SectorEdges<const BANDS: usize> {
    sectors: Vec<[Option<Edge>; BANDS]>,
    steepest: Vec<f64>,
    steepest_of_all: f64,
}

impl<const BANDS: usize> SectorEdges<BANDS> {
    /// The steepest tangent of all, then per sector its steepest and its bands' edges as range and
    /// tangent (NaN for an empty band), in single precision.
    fn write_f32(&self, out: &mut Vec<f32>) {
        out.push(self.steepest_of_all as f32);
        for (edges, steepest) in self.sectors.iter().zip(&self.steepest) {
            out.push(*steepest as f32);
            for edge in edges {
                out.extend(edge.map_or([f32::NAN; 2], |edge| {
                    [edge.range_m as f32, edge.tangent as f32]
                }));
            }
        }
    }

    fn new(sectors: usize) -> Self {
        SectorEdges {
            sectors: vec![[None; BANDS]; sectors],
            steepest: vec![f64::NEG_INFINITY; sectors],
            steepest_of_all: f64::NEG_INFINITY,
        }
    }

    fn clear(&mut self) {
        self.sectors.fill([None; BANDS]);
        self.steepest.fill(f64::NEG_INFINITY);
        self.steepest_of_all = f64::NEG_INFINITY;
    }

    fn offer(&mut self, sector: usize, band: usize, edge: Edge) {
        let slot = &mut self.sectors[sector][band];
        if slot.is_none_or(|kept| edge.tangent > kept.tangent) {
            *slot = Some(edge);
        }
        self.steepest[sector] = self.steepest[sector].max(edge.tangent);
        self.steepest_of_all = self.steepest_of_all.max(edge.tangent);
    }

    /// The largest edge loss toward `point_m` (east, north, height above the receiver) over the
    /// edges of its sector nearer than it.
    fn loss_db(&self, point_m: [f64; 3]) -> f64 {
        let range_m = point_m[0].hypot(point_m[1]);
        if range_m <= 1.0 || point_m[2] >= self.steepest_of_all * range_m {
            return 0.0;
        }
        self.loss_in_sector_db(sector_of(point_m, self.sectors.len()), range_m, point_m[2])
    }

    /// The largest edge loss toward a point of `sector`, `range_m` away and `up_m` above the
    /// receiver, over the sector's edges nearer than it.
    fn loss_in_sector_db(&self, sector: usize, range_m: f64, up_m: f64) -> f64 {
        if up_m >= self.steepest[sector] * range_m {
            return 0.0;
        }
        self.sectors[sector]
            .iter()
            .flatten()
            .map(|edge| edge_loss_db(edge.range_m, edge.tangent * edge.range_m, range_m, up_m))
            .fold(0.0, f64::max)
    }
}

/// The sector (anticlockwise from east) holding a direction.
fn sector_of(point_m: [f64; 3], sectors: usize) -> usize {
    let angle = point_m[1].atan2(point_m[0]).rem_euclid(TAU);
    ((angle / TAU * sectors as f64) as usize).min(sectors - 1)
}

/// The unit direction of a sector's centre.
fn sector_direction(sector: usize, sectors: usize) -> [f64; 2] {
    let (sin, cos) = ((sector as f64 + 0.5) * TAU / sectors as f64).sin_cos();
    [cos, sin]
}

fn band_of(range_m: f64, limits: &[f64]) -> usize {
    limits
        .iter()
        .position(|&limit| range_m <= limit + 0.5)
        .unwrap_or(limits.len() - 1)
}

/// Both horizons of one receiver.
#[derive(Debug, Clone, PartialEq)]
pub struct Horizons {
    terrain: SectorEdges<HORIZON_BANDS>,
    buildings: SectorEdges<HORIZON_BANDS>,
}

impl Horizons {
    /// Empty horizons for reuse with [`Horizons::rebuild`].
    pub fn empty() -> Self {
        Horizons {
            terrain: SectorEdges::new(TERRAIN_SECTORS),
            buildings: SectorEdges::new(BUILDING_SECTORS),
        }
    }

    /// Rebuilds both horizons in place for `position` (click metres) and `altitude_m`, reusing
    /// `crossings`; identical to [`Horizons::build`].
    pub fn rebuild(
        &mut self,
        ground: &Ground,
        obstacles: &Scene<'_>,
        position: [f64; 2],
        altitude_m: f64,
        own_footprint: u64,
        crossings: &mut Vec<Crossing>,
    ) -> Result<(), String> {
        self.terrain.clear();
        self.buildings.clear();
        let (x, y) = (position[0], position[1]);
        let edge = |range_m, tangent| Edge { range_m, tangent };
        let mut reader = ground.height_reader();
        for (sector, &[e, n]) in TERRAIN_DIRS.iter().enumerate() {
            for &(r, band) in &*TERRAIN_RANGES {
                if let Some(h) = reader.read_height_m([x + e * r, y + n * r])? {
                    self.terrain
                        .offer(sector, band, edge(r, (h - altitude_m) / r));
                }
            }
        }
        let reach_m = BUILDING_BAND_LIMITS_M[HORIZON_BANDS - 1];
        for (sector, &[e, n]) in BUILDING_DIRS.iter().enumerate() {
            obstacles.crossings(position, [x + e * reach_m, y + n * reach_m], crossings)?;
            for c in crossings
                .iter()
                .filter(|c| c.building && c.footprint_id != own_footprint)
            {
                let r = c.t * reach_m;
                if r <= BUILDING_NEAREST_EDGE_M {
                    continue;
                }
                let roof = reader.height_m_at([x + e * r, y + n * r])? + c.height_m;
                let b = band_of(r, &BUILDING_BAND_LIMITS_M);
                self.buildings
                    .offer(sector, b, edge(r, (roof - altitude_m) / r));
            }
        }
        Ok(())
    }

    /// The horizons of the receiver at `position` (click metres) and `altitude_m`, from terrain
    /// and buildings within their full reaches; fails if a tile is unread. Nodes without terrain
    /// data are skipped. The walls of `own_footprint`, the building a painted point stands in
    /// (0 for none), are no horizon.
    pub fn build(
        ground: &Ground,
        obstacles: &Scene<'_>,
        position: [f64; 2],
        altitude_m: f64,
        own_footprint: u64,
    ) -> Result<Self, String> {
        let (mut h, mut crossings) = (Self::empty(), Vec::new());
        h.rebuild(
            ground,
            obstacles,
            position,
            altitude_m,
            own_footprint,
            &mut crossings,
        )?;
        Ok(h)
    }

    /// The larger of the terrain's and the buildings' loss (dB) toward the buildings' sector
    /// `sector`, `range_m` away and `up_m` above the receiver: what a source there loses
    /// (`physics::doc29::screening::screened_sel_db`), asked by sector where the painter asks
    /// every direction of a receiver (`paint/src/flight_directions.rs`).
    pub fn loss_toward_sector_db(&self, sector: usize, range_m: f64, up_m: f64) -> f64 {
        if range_m <= 1.0 {
            return 0.0;
        }
        let terrain = sector * TERRAIN_SECTORS / BUILDING_SECTORS;
        (self.terrain.loss_in_sector_db(terrain, range_m, up_m))
            .max(self.buildings.loss_in_sector_db(sector, range_m, up_m))
    }

    /// Both horizons as [`HORIZON_FLOATS`] floats for the painter's card: the terrain's, then the
    /// buildings'.
    pub fn write_f32(&self, out: &mut Vec<f32>) {
        self.terrain.write_f32(out);
        self.buildings.write_f32(out);
    }
}

impl ReceiverHorizons for Horizons {
    fn terrain_loss_db(&self, point_m: [f64; 3]) -> f64 {
        self.terrain.loss_db(point_m)
    }

    fn building_loss_db(&self, point_m: [f64; 3]) -> f64 {
        self.buildings.loss_db(point_m)
    }
}

#[cfg(test)]
#[path = "horizons_tests.rs"]
mod tests;
