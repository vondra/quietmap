//! Tests for `poi_join`.

use super::*;
use crate::geometry::lonlat_to_grid;
use std::cell::{Cell, LazyCell};

// ~100×100 m square at Prague as a snapped ring.
fn square_ring() -> Vec<(i32, i32)> {
    [
        (14.0, 50.0),
        (14.001_394, 50.0),
        (14.001_394, 50.000_904),
        (14.0, 50.000_904),
    ]
    .iter()
    .map(|&(lon, lat)| lonlat_to_grid(lon, lat))
    .collect()
}

fn poi_line(sq: u32, lon: f64, lat: f64, class: u8) -> String {
    let (gx, gy) = lonlat_to_grid(lon, lat);
    format!("{sq}\t{gx}\t{gy}\t{class}")
}

#[test]
fn poi_inside_yes_building_reclassifies() {
    let sq = crate::geometry::square_of(50.0005, 14.0005);
    let idx = PoiIndex::from_lines(
        [poi_line(
            sq.y as u32 * 512 + sq.x as u32,
            14.0005,
            50.0005,
            ids::SETTLEMENT_FOOD_RETAIL,
        )]
        .into_iter(),
    );
    let stats = JoinStats::default();
    let footprint = LazyCell::new(|| PreparedRing::new(&square_ring()));
    let out = joined_building_type(0, || footprint.as_ref(), sq, &idx, &stats);
    assert_eq!(out, ids::SETTLEMENT_FOOD_RETAIL);
    assert_eq!(stats.report(), (1, 1));
}

#[test]
fn poi_outside_footprint_is_ignored() {
    let sq = crate::geometry::square_of(50.0, 14.0);
    let idx = PoiIndex::from_lines(
        [poi_line(sq.y as u32 * 512 + sq.x as u32, 14.5, 50.5, 4)].into_iter(),
    );
    let stats = JoinStats::default();
    let footprint = LazyCell::new(|| PreparedRing::new(&square_ring()));
    assert_eq!(
        joined_building_type(0, || footprint.as_ref(), sq, &idx, &stats),
        0
    );
    assert_eq!(stats.report().1, 0);
}

#[test]
fn explicit_building_is_never_downgraded() {
    let sq = crate::geometry::square_of(50.0005, 14.0005);
    let idx = PoiIndex::from_lines(
        [poi_line(
            sq.y as u32 * 512 + sq.x as u32,
            14.0005,
            50.0005,
            ids::SETTLEMENT_HOSPITALITY,
        )]
        .into_iter(),
    );
    let stats = JoinStats::default();
    // building=hospital (4) with a cafe POI inside must stay 4.
    assert_eq!(
        joined_building_type(
            4,
            || panic!("typed building needs no footprint"),
            sq,
            &idx,
            &stats
        ),
        4
    );
    assert_eq!(
        joined_building_type(
            0,
            || panic!("empty POI index needs no footprint"),
            sq,
            &PoiIndex::default(),
            &stats
        ),
        0
    );
    assert_eq!(stats.report(), (0, 0));
}

#[test]
fn highest_priority_poi_wins() {
    let sq = crate::geometry::square_of(50.0005, 14.0005);
    let id = sq.y as u32 * 512 + sq.x as u32;
    let idx = PoiIndex::from_lines(
        [
            poi_line(id, 14.0003, 50.0003, ids::SETTLEMENT_HOSPITALITY),
            poi_line(id, 14.0006, 50.0006, 3),
        ]
        .into_iter(),
    );
    let stats = JoinStats::default();
    let preparations = Cell::new(0);
    let footprint = LazyCell::new(|| {
        preparations.set(preparations.get() + 1);
        PreparedRing::new(&square_ring())
    });
    assert_eq!(
        joined_building_type(0, || footprint.as_ref(), sq, &idx, &stats),
        3
    );
    assert_eq!(preparations.get(), 1);
    assert_eq!(stats.report(), (1, 1));
}

#[test]
fn indexed_join_keeps_boundary_containment_and_first_equal_priority() {
    let square = crate::geometry::square_of(50.0005, 14.0005);
    let key = spill_key(square);
    let footprint = PreparedRing::new(&square_ring()).unwrap();
    for (first, second) in [(5, 6), (6, 5)] {
        let index = PoiIndex::from_lines(
            [
                poi_line(key, 14.0, 50.0003, first),
                poi_line(key, 14.0007, 50.0004, second),
                poi_line(key, 14.01, 50.0004, 3),
            ]
            .into_iter(),
        );
        assert_eq!(
            joined_building_type(
                0,
                || Some(&footprint),
                square,
                &index,
                &JoinStats::default()
            ),
            first
        );
    }
}
