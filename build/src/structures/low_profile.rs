//! The low-profile height cap (dev4 `low_profile.rs`, 2026-08-02, after garage colonies in Dobris
//! screened as 8 m walls): a height that is no per-building knowledge caps at one floor when a
//! garage-class or silent-class OSM building of comparable area stands within 15 m.

use crate::dev4::z30_corner_mercator_m;
use crate::geodesy::{METRES_PER_DEGREE_LON_EQUATORIAL as DEV4_DEGREE_M, mercator_y_to_lat_deg};
use std::collections::HashMap;

/// (latitude, longitude, area) of low-class OSM buildings by bucket.
type LowProfileBuckets = HashMap<(i32, i32), Vec<(f64, f64, f32)>>;

/// Positions and areas of the low-class OSM buildings of one square, in ~55 m buckets.
#[derive(Default)]
pub struct LowProfileLookup {
    buckets: LowProfileBuckets,
}

impl LowProfileLookup {
    /// Bucket edge 1/2000 degree (~55 m).
    const GRID: f64 = 2000.0;
    const MATCH_M: f64 = 15.0;
    const AREA_RATIO: (f32, f32) = (0.4, 2.5);
    /// One floor, the structures builder's floor height and surveyed greenhouse/shed median.
    pub const LOW_HEIGHT_M: f32 = 3.0;
    /// Settlement classes 7 (garage, carport, parking) and 10 (silent: shed, roof, hut,
    /// greenhouse, container), the structurally low tail.
    const LOW_CLASSES: [u8; 2] = [7, 10];

    pub fn is_low_class(building_type: u8) -> bool {
        Self::LOW_CLASSES.contains(&building_type)
    }

    /// Records one OSM building; any other class is ignored, so the class rule stays here.
    pub fn insert_if_low(&mut self, building_type: u8, lat: f64, lon: f64, area_m2: f32) {
        if !Self::LOW_CLASSES.contains(&building_type) {
            return;
        }
        let key = (
            (lat * Self::GRID).floor() as i32,
            (lon * Self::GRID).floor() as i32,
        );
        self.buckets
            .entry(key)
            .or_default()
            .push((lat, lon, area_m2));
    }

    /// The height, capped at one floor when it is no per-building knowledge and a matching low
    /// building sits at (nearly) the same spot with a comparable footprint. The answer on any
    /// match is the constant, so the unordered buckets cannot change it.
    pub fn capped_height(
        &self,
        height_m: f32,
        height_is_per_building: bool,
        lat: f64,
        lon: f64,
        area_m2: f32,
    ) -> f32 {
        if height_is_per_building || height_m <= Self::LOW_HEIGHT_M || self.buckets.is_empty() {
            return height_m;
        }
        let key_lat = (lat * Self::GRID).floor() as i32;
        let key_lon = (lon * Self::GRID).floor() as i32;
        let m_per_deg_lon = DEV4_DEGREE_M * lat.to_radians().cos().max(0.1);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let Some(rows) = self.buckets.get(&(key_lat + dy, key_lon + dx)) else {
                    continue;
                };
                for &(building_lat, building_lon, building_area) in rows {
                    let north_m = (building_lat - lat) * DEV4_DEGREE_M;
                    let east_m = (building_lon - lon) * m_per_deg_lon;
                    if north_m * north_m + east_m * east_m > Self::MATCH_M * Self::MATCH_M {
                        continue;
                    }
                    let ratio = if building_area > 0.0 {
                        area_m2 / building_area
                    } else {
                        f32::MAX
                    };
                    if ratio >= Self::AREA_RATIO.0 && ratio <= Self::AREA_RATIO.1 {
                        return Self::LOW_HEIGHT_M;
                    }
                }
            }
        }
        height_m
    }
}

/// dev4 `height_is_per_building`: sources 2 (a footprint-area typology) and 4 (the retired GHSL
/// cell average) know nothing about the individual building; every other source measured or
/// mapped it.
pub fn height_is_per_building(height_source: u8) -> bool {
    use crate::codes::HeightSource;
    height_source != HeightSource::AreaDefault as u8
        && height_source != HeightSource::FallbackDefault as u8
}

/// dev4 `ring_area_m2`: the Web Mercator shoelace of the z30 corners times cos^2 of their mean
/// latitude, at least 1 m^2 (the low-profile cap's area when the row has none).
pub fn ring_area_m2(ring: &[(i32, i32)]) -> f64 {
    let points: Vec<[f64; 2]> = ring
        .iter()
        .map(|&(gx, gy)| z30_corner_mercator_m(gx, gy))
        .collect();
    let mean_y = points.iter().map(|p| p[1]).sum::<f64>() / points.len() as f64;
    let mean_lat_deg = mercator_y_to_lat_deg(mean_y);
    let cos = mean_lat_deg.to_radians().cos();
    let n = points.len();
    let shoelace: f64 = (0..n)
        .map(|i| points[i][0] * points[(i + 1) % n][1] - points[(i + 1) % n][0] * points[i][1])
        .sum();
    ((shoelace / 2.0).abs() * cos * cos).max(1.0)
}

#[cfg(test)]
#[path = "low_profile_tests.rs"]
mod tests;
