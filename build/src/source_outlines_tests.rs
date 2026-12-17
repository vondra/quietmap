//! Tests for `source_outlines`.

use super::*;
use crate::dev4::degrees_to_z30;

#[test]
fn mapped_rings_close_without_spanning_the_world_or_inventing_an_area() {
    let ring: Vec<_> = [(10.0, 179.99), (10.01, -179.99), (10.0, -179.99)]
        .into_iter()
        .map(|(lat, lon)| degrees_to_z30(lat, lon))
        .collect();
    let polygon = geometry(&ring, &[]).unwrap();
    let points = polygon["coordinates"][0].as_array().unwrap();
    assert_eq!(points.len(), 4);
    assert_eq!(points.first(), points.last());
    for point in points {
        assert!((point[0].as_f64().unwrap() - 180.0).abs() < 0.02);
        assert!((point[1].as_f64().unwrap() - 10.0).abs() < 0.02);
    }
    assert!(geometry(&[], &[]).is_none());
    assert!(geometry(&ring[..2], &[]).is_none());
    assert!(geometry(&[ring[0]; 4], &[]).is_none());

    // Inner hole rings survive as GeoJSON polygon interior rings.
    let outer: Vec<_> = [(50.0, 14.0), (50.0, 14.1), (50.1, 14.1), (50.1, 14.0)]
        .into_iter()
        .map(|(lat, lon)| degrees_to_z30(lat, lon))
        .collect();
    let hole: Vec<_> = [
        (50.03, 14.03),
        (50.03, 14.07),
        (50.07, 14.07),
        (50.07, 14.03),
    ]
    .into_iter()
    .map(|(lat, lon)| degrees_to_z30(lat, lon))
    .collect();
    let with_hole = geometry(&outer, &[hole]).unwrap();
    assert_eq!(with_hole["coordinates"].as_array().unwrap().len(), 2);
}
