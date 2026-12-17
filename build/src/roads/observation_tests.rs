//! Tests for `observation`.

use super::*;

pub(super) fn observation() -> Observation {
    Observation {
        identity: "counter".into(),
        input_id: "survey".into(),
        source_id: 1,
        source_rank: 1,
        measured: true,
        country: 0,
        observed_start: "2000-01-01".into(),
        observed_end: "2000-12-31".into(),
        count_basis: CountBasis::BothDirections,
        time_basis: TimeBasis::AnnualDaily,
        direction: 0,
        reference: "A1".into(),
        geometry: vec![vec![[0.0, 0.0]]],
        road_class_mask: 1,
        search_radius_m: 100.0,
        reference_required: true,
        vehicle_groups: Vec::new(),
        vehicle_classes: [Some(80.0), None, Some(0.0), None],
        total: Some(100.0),
        estimated_classes: 0,
        daily_factor: 1.0,
        target: Default::default(),
        sample: Default::default(),
    }
}

#[test]
fn missing_classes_keep_the_observed_zero_and_fill_only_the_residual() {
    let (counts, flags) = observation().daily_classes([0.8, 0.1, 0.05, 0.05]).unwrap();
    assert_eq!(counts, [80.0, 15.0, 0.0, 5.0]);
    assert_eq!(flags, 0b1010);
    let mut row = observation();
    row.vehicle_classes = [Some(80.0), Some(10.0), Some(0.0), Some(10.0)];
    row.estimated_classes = 15;
    assert_eq!(
        row.daily_classes([0.25; 4]).unwrap().0,
        [80.0, 10.0, 0.0, 10.0]
    );
}

#[test]
fn missing_motorcycles_are_inferred_without_replacing_the_counted_motor_vehicles() {
    let mut row = observation();
    row.vehicle_classes = [Some(80.0), Some(10.0), Some(0.0), None];
    row.total = None;
    let (classes, flags) = row.daily_classes([80.0, 10.0, 0.0, 10.0]).unwrap();
    assert_eq!(classes, [80.0, 10.0, 0.0, 10.0]);
    assert_eq!(flags, 8);
}

#[test]
fn intervals_are_observed_time_and_the_state_cutoff_is_exclusive() {
    let row = observation();
    assert!(
        row.validate(NaiveDate::from_ymd_opt(2001, 1, 1).unwrap())
            .is_ok()
    );
    assert!(
        row.validate(NaiveDate::from_ymd_opt(2000, 12, 31).unwrap())
            .is_err()
    );
    let mut missing = row.clone();
    missing.total = None;
    assert!(missing.daily_classes([0.25; 4]).is_ok());
    missing.total = Some(70.0);
    assert!(missing.daily_classes([0.25; 4]).is_err());
}
