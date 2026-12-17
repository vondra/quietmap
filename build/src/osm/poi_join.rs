//! POI-in-footprint spatial join for settlement source classification.

use rstar::{AABB, RTree, primitives::GeomWithData};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::geometry::Square;
use crate::geometry::poly::PreparedRing;
use crate::osm::ids;
use crate::osm::spill::spill_key;

type IndexedPoi = GeomWithData<[f64; 2], (i32, i32, u8, usize)>;

/// Per-square POI points `(gx, gy, class)`, keyed by their spill square id.
#[derive(Default)]
pub struct PoiIndex {
    by_square: HashMap<u32, RTree<IndexedPoi>>,
}

impl PoiIndex {
    /// Parse a `poi_<bucket>.tsv` (`sq, gx, gy, class`). Malformed rows are
    /// skipped (lenient — the join is best-effort coverage).
    pub fn from_lines(lines: impl Iterator<Item = String>) -> Self {
        let mut by_square: HashMap<u32, Vec<(i32, i32, u8)>> = HashMap::new();
        for line in lines {
            let mut it = line.split('\t');
            let (Some(s), Some(gx), Some(gy), Some(class)) =
                (it.next(), it.next(), it.next(), it.next())
            else {
                continue;
            };
            if let (Ok(s), Ok(gx), Ok(gy), Ok(class)) = (
                s.parse::<u32>(),
                gx.parse::<i32>(),
                gy.parse::<i32>(),
                class.parse::<u8>(),
            ) {
                by_square.entry(s).or_default().push((gx, gy, class));
            }
        }
        Self {
            by_square: by_square
                .into_iter()
                .map(|(square, points)| {
                    let points = points
                        .into_iter()
                        .enumerate()
                        .map(|(order, (gx, gy, class))| {
                            let (x, y) = crate::geometry::grid_to_meters(gx, gy);
                            GeomWithData::new([x, y], (gx, gy, class, order))
                        })
                        .collect();
                    (square, RTree::bulk_load(points))
                })
                .collect(),
        }
    }
}

/// Reclassification priority for a POI class — higher wins when several POIs sit
/// in one footprint. School/hospital are the most consequential, then
/// food-retail, then hospitality, then everything else. SILENT never wins
/// (a POI implies activity).
fn poi_priority(class: u8) -> u8 {
    match class {
        3 => 6, // school
        4 => 5, // hospital
        c if c == ids::SETTLEMENT_FOOD_RETAIL => 4,
        c if c == ids::SETTLEMENT_HOSPITALITY => 3,
        5 => 2, // worship
        6 => 2, // hotel
        c if c == ids::SETTLEMENT_SILENT => 0,
        _ => 1, // commercial / public / garage
    }
}

/// Join counters (atomic so the parallel buckets can share one set).
#[derive(Default)]
pub struct JoinStats {
    pub buildings_checked: AtomicU64,
    pub reclassified: AtomicU64,
}

impl JoinStats {
    pub fn report(&self) -> (u64, u64) {
        (
            self.buildings_checked.load(Ordering::Relaxed),
            self.reclassified.load(Ordering::Relaxed),
        )
    }
}

/// The building class after the POI join. `current` is the building's own-tag
/// class; `footprint` is requested only for an eligible building with POIs.
/// Only the residential default (class 0) is eligible.
pub fn joined_building_type<'a>(
    current: u8,
    footprint: impl FnOnce() -> Option<&'a PreparedRing>,
    square: Square,
    index: &PoiIndex,
    stats: &JoinStats,
) -> u8 {
    // Only `building=yes`/apartments (the un-explicit default) can be upgraded.
    if current != 0 {
        return current;
    }
    let Some(pois) = index.by_square.get(&spill_key(square)) else {
        return current;
    };
    let Some(footprint) = footprint() else {
        return current;
    };
    stats.buildings_checked.fetch_add(1, Ordering::Relaxed);
    let mut best: Option<(u8, usize, u8)> = None;
    let [min_x, min_y, max_x, max_y] = footprint.bounds();
    let bounds = AABB::from_corners([min_x, min_y], [max_x, max_y]);
    for point in pois.locate_in_envelope_intersecting(&bounds) {
        let (gx, gy, class, order) = point.data;
        if !footprint.contains(gx, gy) {
            continue;
        }
        let pri = poi_priority(class);
        // The old scan kept its first equal-priority POI; tree traversal order is immaterial.
        if best
            .is_none_or(|(priority, first, _)| pri > priority || (pri == priority && order < first))
        {
            best = Some((pri, order, class));
        }
    }
    match best {
        Some((_, _, class)) if class != current => {
            stats.reclassified.fetch_add(1, Ordering::Relaxed);
            class
        }
        _ => current,
    }
}

#[cfg(test)]
#[path = "poi_join_tests.rs"]
mod tests;
