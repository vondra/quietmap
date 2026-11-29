//! Ring-weighted outdoor surroundings mean out to 200 m from served HM3/HMD PMTiles archives.
//!
//! Outdoor z13 cells (not inside any enclosed building per [`Scene::in_enclosed_building`]) within
//! 200 m of the clicked point—or of a building's exterior and courtyard boundaries when the click
//! lands indoors—are grouped into twenty 10 m rings weighted linearly by `1 - c/200` (`c` = ring
//! centre). Each quantity (Nden in sone, Lden in linear energy) is averaged and checked for
//! coverage independently by the fraction of populated outdoor ring weight that carries an assessed
//! cell (silence counts; missing cells do not).

use crate::obstacles::{Footprint, Scene};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;
use tiles::geo::{LocalFrame, Mercator, TILES_PER_AXIS};
use tiles::hm3::{
    Metric, NO_LEVEL, TILE_PX, TOTAL_LAYER, cell_lden_energy, cell_sone, decode_metric_tile,
};
use tiles::pmtiles::PmTilesArchive;

/// Outer radius of the surroundings ring mean (m).
pub const SURROUNDINGS_RADIUS_M: f64 = 200.0;
const RING_WIDTH_M: f64 = 10.0;
const RINGS: usize = 20;
/// Minimum share of populated outdoor ring weight that must carry assessed cells for a quantity.
const MIN_COVERAGE_WEIGHT: f64 = 0.5;

/// Resolved immutable heatmap archives for the requested year.
#[derive(Clone, Debug)]
pub struct SurroundingsArchives {
    pub zoom: u8,
    pub nden: PathBuf,
    pub lden: Option<PathBuf>,
}

/// Outdoor surroundings mean around the click or building.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surroundings {
    pub radius_m: u32,
    pub nden_sone: Option<f64>,
    pub lden_energy: Option<f64>,
}

/// Precomputed boundary segment for fast Euclidean point-to-polygon distance.
struct Segment {
    a: [f64; 2],
    dx: f64,
    dy: f64,
    inv_len_sq: f64,
}

impl Segment {
    fn from_pair(a: [f64; 2], b: [f64; 2]) -> Self {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len_sq = dx * dx + dy * dy;
        Self {
            a,
            dx,
            dy,
            inv_len_sq: if len_sq > 0.0 { 1.0 / len_sq } else { 0.0 },
        }
    }

    fn distance_sq(&self, p: [f64; 2]) -> f64 {
        let t = if self.inv_len_sq > 0.0 {
            (((p[0] - self.a[0]) * self.dx + (p[1] - self.a[1]) * self.dy) * self.inv_len_sq)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (ex, ey) = (
            self.a[0] + t * self.dx - p[0],
            self.a[1] + t * self.dy - p[1],
        );
        ex * ex + ey * ey
    }
}

/// Boundary geometry used to measure distance from a building (exterior and courtyards) or point.
struct Boundary {
    low: [f64; 2],
    high: [f64; 2],
    segments: Vec<Segment>,
}

impl Boundary {
    fn of(footprint: Option<&Footprint>) -> Self {
        let Some(footprint) = footprint.filter(|fp| !fp.rings.is_empty()) else {
            return Self {
                low: [0.0, 0.0],
                high: [0.0, 0.0],
                segments: Vec::new(),
            };
        };
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let mut segments = Vec::new();
        for ring in &footprint.rings {
            for &point in &ring.points {
                low[0] = low[0].min(point[0]);
                low[1] = low[1].min(point[1]);
                high[0] = high[0].max(point[0]);
                high[1] = high[1].max(point[1]);
            }
            for edge in ring.points.windows(2) {
                segments.push(Segment::from_pair(edge[0], edge[1]));
            }
            if let (Some(&first), Some(&last)) = (ring.points.first(), ring.points.last())
                && first != last
            {
                segments.push(Segment::from_pair(last, first));
            }
        }
        Self {
            low,
            high,
            segments,
        }
    }

    fn distance_within(&self, point: [f64; 2], limit_m: f64) -> Option<f64> {
        let limit_sq = limit_m * limit_m;
        if self.segments.is_empty() {
            let d_sq = point[0] * point[0] + point[1] * point[1];
            return (d_sq < limit_sq).then(|| d_sq.sqrt());
        }
        let gx = (self.low[0] - point[0])
            .max(point[0] - self.high[0])
            .max(0.0);
        let gy = (self.low[1] - point[1])
            .max(point[1] - self.high[1])
            .max(0.0);
        if gx * gx + gy * gy >= limit_sq {
            return None;
        }
        let mut best_sq = limit_sq;
        for segment in &self.segments {
            best_sq = best_sq.min(segment.distance_sq(point));
        }
        (best_sq < limit_sq).then(|| best_sq.sqrt())
    }
}

#[derive(Clone, Default)]
struct RingAccum {
    outdoor: [u32; RINGS],
    nden_count: [u32; RINGS],
    nden_sum: [f64; RINGS],
    lden_count: [u32; RINGS],
    lden_sum: [f64; RINGS],
}

impl RingAccum {
    fn merge(&mut self, other: &Self) {
        for k in 0..RINGS {
            self.outdoor[k] += other.outdoor[k];
            self.nden_count[k] += other.nden_count[k];
            self.nden_sum[k] += other.nden_sum[k];
            self.lden_count[k] += other.lden_count[k];
            self.lden_sum[k] += other.lden_sum[k];
        }
    }
}

fn ring_weight(ring: usize) -> f64 {
    let centre = (ring as f64 + 0.5) * RING_WIDTH_M;
    1.0 - centre / SURROUNDINGS_RADIUS_M
}

fn finish_quantity(
    outdoor: &[u32; RINGS],
    assessed: &[u32; RINGS],
    sums: &[f64; RINGS],
) -> Option<f64> {
    let mut outdoor_weight = 0.0;
    let mut covered_weight = 0.0;
    let mut populated_weight = 0.0;
    let mut weighted_mean = 0.0;
    for k in 0..RINGS {
        if outdoor[k] == 0 {
            continue;
        }
        let w = ring_weight(k);
        outdoor_weight += w;
        if assessed[k] > 0 {
            covered_weight += w * (f64::from(assessed[k]) / f64::from(outdoor[k]));
            populated_weight += w;
            weighted_mean += w * (sums[k] / f64::from(assessed[k]));
        }
    }
    if outdoor_weight <= 0.0
        || populated_weight <= 0.0
        || covered_weight / outdoor_weight < MIN_COVERAGE_WEIGHT
    {
        return None;
    }
    Some(weighted_mean / populated_weight)
}

fn load_tiles(
    path: &std::path::Path,
    zoom: u8,
    metric: Metric,
    coords: &[(u32, u32)],
) -> Result<HashMap<(u32, u32), Vec<u8>>, String> {
    let archive = match PmTilesArchive::open(path) {
        Ok(archive) => archive,
        Err(_) if !path.exists() => {
            eprintln!("qm-popup: surroundings archive missing: {}", path.display());
            return Ok(HashMap::new());
        }
        Err(error) => return Err(error),
    };
    type DecodedTile = Option<((u32, u32), Vec<u8>)>;
    let decoded: Vec<Result<DecodedTile, String>> = coords
        .par_iter()
        .map(|&(tx, ty)| match archive.read_tile(zoom, tx, ty)? {
            Some(raw) => Ok(Some((
                (tx, ty),
                decode_metric_tile(&raw, TOTAL_LAYER, metric)?,
            ))),
            None => Ok(None),
        })
        .collect();
    let mut tiles = HashMap::with_capacity(coords.len());
    for entry in decoded {
        if let Some((coord, data)) = entry? {
            tiles.insert(coord, data);
        }
    }
    Ok(tiles)
}

/// Valid heatmap tile zoom range for 200 m outdoor surroundings (shared with the server's
/// `SURROUNDINGS_MIN_ZOOM..=SURROUNDINGS_MAX_ZOOM`). The world is painted at z13 (~9.5 m/pixel at
/// the equator, ~6 m at 50 deg N); z12 (~19.1 m/pixel at the equator, ~12 m at 50 deg N) is
/// accepted as the coarsest pyramid zoom compatible with z12 manifests.
pub const SURROUNDINGS_MIN_ZOOM: u8 = 12;
pub const SURROUNDINGS_MAX_ZOOM: u8 = 13;
/// Default surroundings archive zoom when `--surroundings-zoom` is omitted.
pub const SURROUNDINGS_DEFAULT_ZOOM: u8 = SURROUNDINGS_MAX_ZOOM;

/// Computes the 200 m outdoor ring-weighted surroundings mean around `enclosing` (its exterior and
/// courtyard boundaries, even if the building has zero exposed receivers) or around the frame
/// origin for an outdoor click. Returns `Ok(None)` when neither quantity covers at least half of
/// the populated outdoor ring weight.
pub fn compute(
    frame: &LocalFrame,
    obstacles: &Scene<'_>,
    enclosing: Option<&Footprint>,
    archives: &SurroundingsArchives,
) -> Result<Option<Surroundings>, String> {
    if archives.zoom < SURROUNDINGS_MIN_ZOOM || archives.zoom > SURROUNDINGS_MAX_ZOOM {
        return Err(format!("unsupported surroundings zoom {}", archives.zoom));
    }
    let boundary = Boundary::of(enclosing);
    let box_low = [
        boundary.low[0] - SURROUNDINGS_RADIUS_M,
        boundary.low[1] - SURROUNDINGS_RADIUS_M,
    ];
    let box_high = [
        boundary.high[0] + SURROUNDINGS_RADIUS_M,
        boundary.high[1] + SURROUNDINGS_RADIUS_M,
    ];
    let tiles_per_axis = 1i64 << archives.zoom;
    let pixels_per_axis = tiles_per_axis * TILE_PX as i64;
    let z12_to_pixels = (1u64 << (archives.zoom - 12)) as f64 * TILE_PX as f64;
    let nw = frame.to_mercator([box_low[0], box_high[1]]);
    let se = frame.to_mercator([box_high[0], box_low[1]]);
    let px_min = (nw.x * z12_to_pixels).floor() as i64;
    let px_max = (se.x * z12_to_pixels).floor() as i64;
    let py_min = (nw.y * z12_to_pixels)
        .floor()
        .clamp(0.0, (pixels_per_axis - 1) as f64) as i64;
    let py_max = (se.y * z12_to_pixels)
        .floor()
        .clamp(0.0, (pixels_per_axis - 1) as f64) as i64;
    if py_min > py_max || px_min > px_max {
        return Ok(None);
    }

    let mut tile_coords = Vec::new();
    let ty_min = py_min.div_euclid(TILE_PX as i64);
    let ty_max = py_max.div_euclid(TILE_PX as i64);
    let tx_min = px_min.div_euclid(TILE_PX as i64);
    let tx_max = px_max.div_euclid(TILE_PX as i64);
    for ty in ty_min..=ty_max {
        for tx in tx_min..=tx_max {
            let wrapped_tx = tx.rem_euclid(tiles_per_axis) as u32;
            let coord = (wrapped_tx, ty as u32);
            if !tile_coords.contains(&coord) {
                tile_coords.push(coord);
            }
        }
    }

    let (nden_tiles, lden_tiles) = rayon::join(
        || match load_tiles(&archives.nden, archives.zoom, Metric::Nden, &tile_coords) {
            Ok(tiles) => tiles,
            Err(error) => {
                eprintln!("qm-popup: surroundings nden archive failed: {error}");
                HashMap::new()
            }
        },
        || match &archives.lden {
            Some(path) => match load_tiles(path, archives.zoom, Metric::Lden, &tile_coords) {
                Ok(tiles) => tiles,
                Err(error) => {
                    eprintln!("qm-popup: surroundings lden archive failed: {error}");
                    HashMap::new()
                }
            },
            None => HashMap::new(),
        },
    );
    if nden_tiles.is_empty() && lden_tiles.is_empty() {
        return Ok(None);
    }

    let n_z12 = f64::from(TILES_PER_AXIS);
    let rows: Vec<Result<RingAccum, String>> = (py_min..=py_max)
        .into_par_iter()
        .map(|py| {
            let mut accum = RingAccum::default();
            let merc_y = (py as f64 + 0.5) / z12_to_pixels;
            let ty = py.div_euclid(TILE_PX as i64) as u32;
            let local_y = py.rem_euclid(TILE_PX as i64) as usize;
            for px in px_min..=px_max {
                let merc_x = ((px as f64 + 0.5) / z12_to_pixels).rem_euclid(n_z12);
                let pos_m = frame.to_metres(Mercator {
                    x: merc_x,
                    y: merc_y,
                });
                let Some(dist_m) = boundary.distance_within(pos_m, SURROUNDINGS_RADIUS_M) else {
                    continue;
                };
                if obstacles.in_enclosed_building(pos_m)? {
                    continue;
                }
                let ring = ((dist_m / RING_WIDTH_M).floor() as usize).min(RINGS - 1);
                accum.outdoor[ring] += 1;

                let tx = px.div_euclid(TILE_PX as i64).rem_euclid(tiles_per_axis) as u32;
                let local_x = px.rem_euclid(TILE_PX as i64) as usize;
                let cell_index = local_y * TILE_PX + local_x;

                if let Some(tile) = nden_tiles.get(&(tx, ty)) {
                    let byte = tile[cell_index];
                    if byte != NO_LEVEL
                        && let Some(sone) = cell_sone(byte)
                    {
                        accum.nden_count[ring] += 1;
                        accum.nden_sum[ring] += sone;
                    }
                }
                if let Some(tile) = lden_tiles.get(&(tx, ty)) {
                    let byte = tile[cell_index];
                    if byte != NO_LEVEL
                        && let Some(energy) = cell_lden_energy(byte)
                    {
                        accum.lden_count[ring] += 1;
                        accum.lden_sum[ring] += energy;
                    }
                }
            }
            Ok(accum)
        })
        .collect();

    let mut total = RingAccum::default();
    for row in rows {
        total.merge(&row?);
    }

    let nden_sone = finish_quantity(&total.outdoor, &total.nden_count, &total.nden_sum);
    let lden_energy = finish_quantity(&total.outdoor, &total.lden_count, &total.lden_sum);
    if nden_sone.is_none() && lden_energy.is_none() {
        return Ok(None);
    }
    Ok(Some(Surroundings {
        radius_m: SURROUNDINGS_RADIUS_M as u32,
        nden_sone,
        lden_energy,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_weights_sum_to_expected_shares() {
        let total: f64 = (0..RINGS).map(ring_weight).sum();
        assert!((ring_weight(0) / total - 0.0975).abs() < 1e-12);
        let first_100m: f64 = (0..10).map(ring_weight).sum();
        assert!((first_100m / total - 0.75).abs() < 1e-12);
    }

    #[test]
    fn coverage_requires_half_of_populated_ring_weight_independently_per_quantity() {
        let outdoor = [100u32; RINGS];
        // Only outer 100-200 m assessed: 50% of rings, 75% of raw area, but only 25% of ring weight!
        let mut outer_only = [0u32; RINGS];
        let mut sums = [0.0; RINGS];
        for k in 10..RINGS {
            outer_only[k] = 100;
            sums[k] = 100.0 * 4.0;
        }
        assert_eq!(finish_quantity(&outdoor, &outer_only, &sums), None);

        // Inner 100 m assessed (75% of ring weight) -> passes cleanly with exact mean 4.0.
        let mut inner_only = [0u32; RINGS];
        let mut inner_sums = [0.0; RINGS];
        for k in 0..10 {
            inner_only[k] = 100;
            inner_sums[k] = 100.0 * 4.0;
        }
        let result = finish_quantity(&outdoor, &inner_only, &inner_sums).unwrap();
        assert!((result - 4.0).abs() < 1e-12);

        // Silence counts as assessed (0.0 mean, 100% coverage).
        let silent_sums = [0.0; RINGS];
        assert_eq!(finish_quantity(&outdoor, &outdoor, &silent_sums), Some(0.0));
    }

    #[test]
    fn zoom_boundaries_accept_12_and_13_and_refuse_11_and_14() {
        let tile = tiles::geo::TileId { x: 2212, y: 1387 };
        let frame = LocalFrame::at(tile.centre());
        let obstacles = Scene::new(frame);
        let missing = std::path::PathBuf::from("/nonexistent/surroundings-zoom-test.pmtiles");
        for zoom in [12u8, 13u8] {
            let archives = SurroundingsArchives {
                zoom,
                nden: missing.clone(),
                lden: None,
            };
            assert_eq!(
                compute(&frame, &obstacles, None, &archives),
                Ok(None),
                "zoom {zoom} must be accepted"
            );
        }
        for zoom in [11u8, 14u8] {
            let archives = SurroundingsArchives {
                zoom,
                nden: missing.clone(),
                lden: None,
            };
            let err = compute(&frame, &obstacles, None, &archives)
                .expect_err(&format!("zoom {zoom} must be refused"));
            assert!(
                err.contains(&format!("unsupported surroundings zoom {zoom}")),
                "unexpected error for zoom {zoom}: {err}"
            );
        }
    }
}
