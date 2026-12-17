//! Tests for `check`.

use super::*;

/// A cruise segment 100 km long passing 1 km north of a point is read and within reach of it
/// although both its ends lie 50 km away: the check measures the segment, not its ends.
#[test]
fn a_segment_counts_by_its_distance_not_its_ends() {
    let point = CheckPoint {
        lat: 50.0,
        lon: 14.0,
        ground_m: 0.0,
    };
    let north = 1_000.0 / METRES_PER_DEGREE;
    let across = 50_000.0 / (METRES_PER_DEGREE * 50f64.to_radians().cos());
    let (start, end) = ([50.0 + north, 14.0 - across], [50.0 + north, 14.0 + across]);
    assert!(within(&point, start, end, 1_001.0));
    assert!(!within(&point, start, end, 999.0));
    let distance = super::super::events::horizontal_distance_m(
        [-50_000.0, 1_000.0, 9_000.0],
        [50_000.0, 1_000.0, 9_000.0],
    );
    assert!((distance - 1_000.0).abs() < 1e-9);
}
