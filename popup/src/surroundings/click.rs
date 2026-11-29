//! The surroundings of a click: the rings measured from the clicked point, or from the exterior
//! and courtyard boundaries of the building it lands in.

use super::{
    RingSums, SURROUNDINGS_MAX_ZOOM, SURROUNDINGS_MIN_ZOOM, SURROUNDINGS_RADIUS_M, Surroundings,
    SurroundingsArchives, decode_tiles, linear, ring_of,
};
use crate::obstacles::{Footprint, Scene};
use rayon::prelude::*;
use std::collections::HashMap;
use tiles::geo::{LocalFrame, Mercator, TILES_PER_AXIS};
use tiles::hm3::{Metric, TILE_PX};
use tiles::pmtiles::PmTilesArchive;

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
pub(super) struct Boundary {
    pub(super) low: [f64; 2],
    pub(super) high: [f64; 2],
    segments: Vec<Segment>,
}

impl Boundary {
    pub(super) fn of(footprint: Option<&Footprint>) -> Self {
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

    /// The squared distance (m²) to the boundary's segments from each of a row of points, `step_m`
    /// apart eastward from `start`: a segment at a time over the row, which vectorises (a tile
    /// measures some thousand buildings, each over some thousand cells).
    pub(super) fn distances_sq_along_row(
        &self,
        start: [f64; 2],
        step_m: f64,
        distances_sq: &mut [f32],
    ) {
        distances_sq.fill(f32::INFINITY);
        for segment in &self.segments {
            let (dx, dy, inv_len_sq) = (
                segment.dx as f32,
                segment.dy as f32,
                segment.inv_len_sq as f32,
            );
            let (first_east, north) = (
                (start[0] - segment.a[0]) as f32,
                (start[1] - segment.a[1]) as f32,
            );
            for (at, nearest) in distances_sq.iter_mut().enumerate() {
                let east = first_east + at as f32 * step_m as f32;
                let t = ((east * dx + north * dy) * inv_len_sq).clamp(0.0, 1.0);
                let (ex, ey) = (t * dx - east, t * dy - north);
                *nearest = nearest.min(ex * ex + ey * ey);
            }
        }
    }

    pub(super) fn distance_within(&self, point: [f64; 2], limit_m: f64) -> Option<f64> {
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

/// The total's cells of the tiles at `coords` of an archive, which a click answers without: a
/// missing archive holds no tile.
fn load_tiles(
    path: &std::path::Path,
    zoom: u8,
    metric: Metric,
    coords: &[(u32, u32)],
) -> Result<HashMap<(u32, u32), Vec<u8>>, String> {
    match PmTilesArchive::open(path) {
        Ok(archive) => decode_tiles(&archive, zoom, metric, coords),
        Err(_) if !path.exists() => {
            eprintln!("qm-popup: surroundings archive missing: {}", path.display());
            Ok(HashMap::new())
        }
        Err(error) => Err(error),
    }
}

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
    let rows: Vec<Result<[RingSums; 2], String>> = (py_min..=py_max)
        .into_par_iter()
        .map(|py| {
            let mut sums = [RingSums::default(), RingSums::default()];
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
                let tx = px.div_euclid(TILE_PX as i64).rem_euclid(tiles_per_axis) as u32;
                let cell_index = local_y * TILE_PX + px.rem_euclid(TILE_PX as i64) as usize;
                let quantities = [(&nden_tiles, Metric::Nden), (&lden_tiles, Metric::Lden)];
                for (sums, (tiles, metric)) in sums.iter_mut().zip(quantities) {
                    let cell = tiles.get(&(tx, ty)).map(|tile| tile[cell_index]);
                    sums.add(ring_of(dist_m), cell.and_then(|byte| linear(metric, byte)));
                }
            }
            Ok(sums)
        })
        .collect();

    let mut total = [RingSums::default(), RingSums::default()];
    for row in rows {
        let row = row?;
        total[0].merge(&row[0]);
        total[1].merge(&row[1]);
    }
    let (nden_sone, lden_energy) = (total[0].mean(), total[1].mean());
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
