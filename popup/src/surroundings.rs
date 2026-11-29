//! The surroundings of a place: the ring-weighted mean of the outdoor cells of the served
//! heatmap's total (HM3/HMD PMTiles archives) out to 200 m.
//!
//! Outdoor cells (not inside any enclosed building per [`Scene::in_enclosed_building`]) within
//! 200 m are grouped into twenty 10 m rings weighted linearly by `1 - c/200` (`c` = ring centre).
//! Each quantity (Nden in sone, Lden in linear energy) is averaged and checked for coverage
//! independently by the fraction of populated outdoor ring weight that carries an assessed cell
//! (silence counts; missing cells do not). [`click`] measures the rings from a clicked point or
//! from a building's exterior and courtyard boundaries, [`tile`] at every pixel of a map tile.
//!
//! [`Scene::in_enclosed_building`]: crate::obstacles::Scene::in_enclosed_building

pub mod click;
mod grid;
pub mod tile;

pub use click::compute;
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;
use tiles::hm3::{Metric, TOTAL_LAYER, cell_lden_energy, cell_sone, decode_metric_tile};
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

/// A cell's linear quantity, the one a mean is taken of: loudness (sone) for Nden, energy for
/// Lden; `None` for a cell not assessed.
fn linear(metric: Metric, byte: u8) -> Option<f64> {
    match metric {
        Metric::Nden => cell_sone(byte),
        Metric::Lden => cell_lden_energy(byte),
    }
}

/// The ring of a cell `distance_m` (under [`SURROUNDINGS_RADIUS_M`]) away.
fn ring_of(distance_m: f64) -> usize {
    ((distance_m / RING_WIDTH_M).floor() as usize).min(RINGS - 1)
}

fn ring_weight(ring: usize) -> f64 {
    let centre = (ring as f64 + 0.5) * RING_WIDTH_M;
    1.0 - centre / SURROUNDINGS_RADIUS_M
}

/// One quantity's cells by ring: the outdoor cells, those of them assessed, and the assessed
/// cells' linear sum.
#[derive(Clone, Default)]
struct RingSums {
    outdoor: [u32; RINGS],
    assessed: [u32; RINGS],
    sum: [f64; RINGS],
}

impl RingSums {
    /// Counts an outdoor cell of `ring`, with its linear quantity where it is assessed.
    fn add(&mut self, ring: usize, linear: Option<f64>) {
        self.outdoor[ring] += 1;
        if let Some(linear) = linear {
            self.assessed[ring] += 1;
            self.sum[ring] += linear;
        }
    }

    fn merge(&mut self, other: &Self) {
        for k in 0..RINGS {
            self.outdoor[k] += other.outdoor[k];
            self.assessed[k] += other.assessed[k];
            self.sum[k] += other.sum[k];
        }
    }

    /// The ring-weighted mean of the rings' means; `None` where the assessed cells cover under
    /// [`MIN_COVERAGE_WEIGHT`] of the outdoor ring weight.
    fn mean(&self) -> Option<f64> {
        let mut outdoor_weight = 0.0;
        let mut covered_weight = 0.0;
        let mut populated_weight = 0.0;
        let mut weighted_mean = 0.0;
        for k in 0..RINGS {
            if self.outdoor[k] == 0 {
                continue;
            }
            let w = ring_weight(k);
            outdoor_weight += w;
            if self.assessed[k] > 0 {
                covered_weight += w * (f64::from(self.assessed[k]) / f64::from(self.outdoor[k]));
                populated_weight += w;
                weighted_mean += w * (self.sum[k] / f64::from(self.assessed[k]));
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
}

/// The total's cells of the archive's tiles at `coords`, those it holds.
fn decode_tiles(
    archive: &PmTilesArchive,
    zoom: u8,
    metric: Metric,
    coords: &[(u32, u32)],
) -> Result<HashMap<(u32, u32), Vec<u8>>, String> {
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
    fn coverage_requires_half_of_populated_ring_weight() {
        let outdoor = [100u32; RINGS];
        // Only outer 100-200 m assessed: 50% of rings, 75% of raw area, but only 25% of ring weight!
        let mut outer_only = RingSums {
            outdoor,
            ..RingSums::default()
        };
        for k in 10..RINGS {
            outer_only.assessed[k] = 100;
            outer_only.sum[k] = 100.0 * 4.0;
        }
        assert_eq!(outer_only.mean(), None);

        // Inner 100 m assessed (75% of ring weight) -> passes cleanly with exact mean 4.0.
        let mut inner_only = RingSums {
            outdoor,
            ..RingSums::default()
        };
        for k in 0..10 {
            inner_only.assessed[k] = 100;
            inner_only.sum[k] = 100.0 * 4.0;
        }
        assert!((inner_only.mean().unwrap() - 4.0).abs() < 1e-12);

        // Silence counts as assessed (0.0 mean, 100% coverage).
        let silent = RingSums {
            outdoor,
            assessed: outdoor,
            sum: [0.0; RINGS],
        };
        assert_eq!(silent.mean(), Some(0.0));
    }
}
