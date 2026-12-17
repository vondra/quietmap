//! Tests for `low_profile`.

use super::*;

/// A defaulted height caps only when a low-class building matches by position and
/// comparable area; per-building heights, far buildings, other classes and wild area ratios
/// keep the original height.
#[test]
fn low_profile_cap_matrix() {
    let (lat, lon) = (49.7778, 14.1636);
    let mut lookup = LowProfileLookup::default();
    lookup.insert_if_low(7, lat, lon, 22.0);
    lookup.insert_if_low(1, lat, lon, 22.0);
    assert_eq!(lookup.capped_height(8.0, false, lat, lon, 24.0), 3.0);
    assert_eq!(lookup.capped_height(14.5, false, lat, lon, 24.0), 3.0);
    assert_eq!(lookup.capped_height(8.0, true, lat, lon, 24.0), 8.0);
    assert_eq!(lookup.capped_height(21.4, true, lat, lon, 24.0), 21.4);
    assert_eq!(
        lookup.capped_height(8.0, false, lat + 0.0003, lon, 24.0),
        8.0
    );
    assert_eq!(lookup.capped_height(8.0, false, lat, lon, 600.0), 8.0);
    assert_eq!(lookup.capped_height(2.5, false, lat, lon, 24.0), 2.5);
    let empty = LowProfileLookup::default();
    assert_eq!(empty.capped_height(8.0, false, lat, lon, 24.0), 8.0);
    assert!(!height_is_per_building(2) && !height_is_per_building(4));
    assert!(height_is_per_building(0) && height_is_per_building(5));
}

#[test]
fn the_cap_area_of_a_ring_is_its_ground_area() {
    // A 20 x 20 m square at 50 N in z30 corners: 20 m of ground is 20 / cos(50 deg) Mercator m.
    let (gx, gy) = (579_939_889, 709_936_176);
    let side = (20.0 / 50f64.to_radians().cos() / 0.037_322_767_717_044_72).round() as i32;
    let square = [
        (gx, gy),
        (gx + side, gy),
        (gx + side, gy + side),
        (gx, gy + side),
    ];
    let area = ring_area_m2(&square);
    assert!((area - 400.0).abs() < 8.0, "{area}");
    assert_eq!(ring_area_m2(&[(gx, gy), (gx + 1, gy), (gx, gy + 1)]), 1.0);
}
