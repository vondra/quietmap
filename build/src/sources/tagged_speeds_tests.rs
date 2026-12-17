//! Tests for `tagged_speeds`.

use super::*;

#[test]
fn rural_minor_roads_are_signed_below_the_open_road_limit() {
    let tables = SourceTables::test_fixture();
    let iso = |code: &[u8; 2]| u16::from_le_bytes(*code);
    assert_eq!(tagged_speed_kmh(tables, 9, iso(b"CZ"), 1), Some(50.0));
    assert_eq!(tagged_speed_kmh(tables, 9, iso(b"TH"), 1), Some(50.0));
    assert_eq!(tagged_speed_kmh(tables, 9, iso(b"TH"), 0), None);
    assert_eq!(tagged_speed_kmh(tables, 0, iso(b"TH"), 1), None);
}
