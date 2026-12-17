//! Tests for `read`.

use super::*;

/// A segment from 179.99 E to 179.99 W is two halves meeting at the antimeridian, each on its
/// own side, its middle's latitude and altitude where they meet; a segment beside it is one.
#[test]
fn a_segment_across_the_antimeridian_is_cut_there() {
    let segment = FlightSegment {
        start: [10.0, 179.99, 10_000.0],
        end: [10.02, -179.99, 10_100.0],
        ..FlightSegment::default()
    };
    let halves = split_at_antimeridian(segment.clone());
    assert_eq!(halves.len(), 2);
    assert_eq!(halves[0].start, segment.start);
    assert_eq!(halves[1].end, segment.end);
    assert!((halves[0].end[0] - 10.01).abs() < 1e-9 && (halves[0].end[2] - 10_050.0).abs() < 1e-6);
    assert!(halves[0].end[1] > 179.9999 && halves[1].start[1] < -179.9999);
    assert!((halves[0].end[1] as f32) < 180.0 && (halves[1].start[1] as f32) > -180.0);
    let beside = FlightSegment {
        start: [10.0, 179.0, 10_000.0],
        end: [10.0, 179.5, 10_000.0],
        ..FlightSegment::default()
    };
    assert_eq!(split_at_antimeridian(beside.clone()), vec![beside]);
}

/// Three touching segments of one flight speeding from 150 to 170 kt, then another flight: the
/// middle one reads the central difference, the ends one-sided, the lone flight none; a gap
/// leaves both sides unknown; the landing roll is no neighbour; a glitch and a missing speed
/// are unknown, not the cap.
#[test]
fn accelerations_come_from_the_flights_airborne_neighbours() {
    let ends = [
        ([0.0, 0.0], [0.0, 1.0]),
        ([0.0, 1.0], [0.0, 2.0]),
        ([0.0, 2.0], [0.0, 3.0]),
        ([5.0, 5.0], [5.0, 6.0]),
    ];
    let flight = [1, 1, 1, 2];
    let speed = [150.0, 160.0, 170.0, 200.0];
    let length = [1_000.0, 1_000.0, 1_000.0, 1_000.0];
    let airborne = [1; 4];
    let a = accelerations(&flight, &ends, &speed, &length, &airborne);
    let v = |kt: f64| kt * KNOT_MS;
    let close = |got: Option<f64>, want: f64| (got.unwrap() - want).abs() < 1e-12;
    assert!(close(a[1], (v(170.0).powi(2) - v(150.0).powi(2)) / 4_000.0));
    assert!(close(a[0], (v(160.0).powi(2) - v(150.0).powi(2)) / 2_000.0));
    assert!(close(a[2], (v(170.0).powi(2) - v(160.0).powi(2)) / 2_000.0));
    assert_eq!(a[3], None);
    let gap = [ends[0], ([0.0, 1.5], [0.0, 2.0])];
    assert_eq!(
        accelerations(&[1, 1], &gap, &speed[..2], &length[..2], &[1, 1]),
        vec![None, None]
    );
    let landed = accelerations(
        &[1, 1, 1],
        &ends[..3],
        &[145.0, 140.0, 40.0],
        &[1_000.0, 1_000.0, 600.0],
        &[1, 1, PHASE_GROUND],
    );
    assert!(close(
        landed[1],
        (v(140.0).powi(2) - v(145.0).powi(2)) / 2_000.0
    ));
    let touching = &ends[..2];
    for glitch in [[95.0, 400.0], [140.0, f32::NAN]] {
        assert_eq!(
            accelerations(&[1, 1], touching, &glitch, &[1_000.0, 1_000.0], &[1, 1]),
            vec![None, None]
        );
    }
}
