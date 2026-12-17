//! Tests for `regional_roads`.

use super::*;
use crate::year::YearInputs;

#[test]
fn the_admitted_grid_joins_the_right_counts_and_vehicle_mixes() {
    let tables = RegionalRoads::read(&YearInputs::product_tables()).unwrap();
    for (country, latitude, longitude, subdivision) in [
        (*b"TH", 13.75, 100.50, 10),
        (*b"TH", 9.47, 99.95, 84),
        (*b"TH", 18.79, 98.98, 50),
        (*b"TH", 11.0, 101.5, 0),
        (*b"US", 41.14, -104.82, 56),
        (*b"US", 34.05, -118.24, 6),
        (*b"US", 33.52, -86.80, 1),
        (*b"US", 19.43, -99.13, 0),
        (*b"TH", 19.0, 102.5, 0),
    ] {
        assert_eq!(
            tables.subdivision(country, latitude, longitude),
            subdivision
        );
    }
    assert!(
        tables
            .reference_count(*b"TH", "4169", 9.47, 99.95)
            .unwrap()
            .3[3]
            > 0.3
    );
    assert_eq!(
        tables
            .reference_count(*b"TH", "AH2;4", 13.08, 99.95)
            .unwrap()
            .0,
        4
    );
    assert!(
        tables
            .reference_count(*b"TH", "336", 13.79, 100.59)
            .is_none()
    );
    assert!(
        tables
            .reference_count(*b"TH", "Sukhumvit", 13.75, 100.50)
            .is_none()
    );
    assert!(tables.reference_count(*b"TH", "1", 13.75, 100.50).is_none());
    assert_eq!(
        tables.reference_count(*b"TH", "7", 13.38, 101.0).unwrap().3[3],
        0.0
    );
    assert!(
        tables
            .reference_count(*b"TH", "1", 14.03, 100.62)
            .unwrap()
            .2
            > 100_000.0
    );
    assert!(
        tables
            .reference_count(*b"TH", "1", 14.80, 100.65)
            .unwrap()
            .2
            < 15_000.0
    );
    let wyoming = tables.vehicle_shares(*b"US", 41.14, -104.82, 0, 1).unwrap();
    let california = tables.vehicle_shares(*b"US", 34.05, -118.24, 0, 2).unwrap();
    assert!(wyoming[1] + wyoming[2] > 0.4 && california[1] + california[2] < 0.15);
    assert!(tables.vehicle_shares(*b"US", 35.0, -50.0, 0, 1).is_none());
    assert!(
        RegionalRoads::default()
            .reference_count(*b"TH", "4169", 9.47, 99.95)
            .is_none()
    );
}
