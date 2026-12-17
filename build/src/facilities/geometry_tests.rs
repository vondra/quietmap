//! Tests for `geometry`.

use super::*;

#[test]
fn mapped_geometry_roundtrips_integer_grid_including_poles_and_dateline() {
    let points = [
        (0, 0),
        (1, 1),
        (1 << 29, 1 << 29),
        ((1 << 30) - 1, (1 << 30) - 1),
    ];
    let mut bytes = (points.len() as u32).to_le_bytes().to_vec();
    for (x, y) in points {
        let (latitude, longitude) = crate::dev4::z30_corner_degrees(x, y);
        assert_eq!(grid_point(longitude, latitude), (x, y));
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
    }
    assert_eq!(
        grid_ring(Some(&mapped_geometry(&bytes).unwrap())).unwrap(),
        points
    );
    assert!(mapped_geometry(&bytes[..bytes.len() - 1]).is_err());
}

#[test]
fn a_registry_area_respects_holes_and_crosses_the_dateline() {
    let outer = vec![
        [179.0, -2.0],
        [-179.0, -2.0],
        [-179.0, 2.0],
        [179.0, 2.0],
        [179.0, -2.0],
    ];
    let hole = vec![
        [179.5, -1.0],
        [-179.5, -1.0],
        [-179.5, 1.0],
        [179.5, 1.0],
        [179.5, -1.0],
    ];
    let parts = vec![vec![outer, hole]];
    assert!(!contains_parts(&parts, [180.0, 0.0]));
    assert!(contains_parts(&parts, [-179.2, 0.0]));
    assert!(!contains_parts(&parts, [0.0, 0.0]));
}
