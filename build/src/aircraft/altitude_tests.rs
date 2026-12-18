//! Altitude rule cases: own geometric altitude, gaps, spikes, the regional offset, the datum.

use super::*;
use crate::aircraft::trace::SURFACE_REPORT;

/// An airborne sample over 0 m terrain at `altitude_ft` (barometric), no geometric altitude.
pub fn sample(timestamp: f64, lat: f32, lon: f32, altitude_ft: f32, speed_kt: f32) -> Sample {
    Sample {
        point: TracePoint {
            timestamp,
            lat,
            lon,
            altitude_ft,
            geometric_altitude_ft: f32::NAN,
            ground_speed_kt: speed_kt,
            track_deg: 90.0,
            vertical_rate_fpm: 0.0,
            flags: 0,
        },
        terrain_m: 0.0,
        altitude_m: altitude_ft * M_PER_FT,
        height_m: altitude_ft * M_PER_FT,
    }
}

fn point(timestamp: f64, barometric_ft: f32, geometric_ft: f32) -> TracePoint {
    let mut point = sample(timestamp, 50.0, 14.0, barometric_ft, 150.0).point;
    point.geometric_altitude_ft = geometric_ft;
    point
}

fn surface(timestamp: f64) -> TracePoint {
    let mut point = point(timestamp, f32::NAN, f32::NAN);
    point.flags = SURFACE_REPORT;
    point
}

const UNDULATION_M: f64 = 45.0;

fn corrected(points: &[TracePoint], regional: &RegionalOffsets) -> (Vec<f32>, AltitudeSource) {
    let terrain = vec![300.0; points.len()];
    let geoid = Geoid::uniform(UNDULATION_M);
    let (samples, source) = samples(
        points,
        &terrain,
        GeometricDatum::Ellipsoid,
        &geoid,
        regional,
    );
    (samples.iter().map(|s| s.altitude_m).collect(), source)
}

fn no_regional() -> RegionalOffsets {
    RegionalOffsets {
        offset_m: HashMap::new(),
    }
}

#[test]
fn a_plausible_geometric_altitude_minus_the_geoid_is_the_altitude() {
    let points: Vec<_> = (0..20)
        .map(|i| point(f64::from(i) * 5.0, 3000.0, 3400.0))
        .collect();
    let (altitudes, source) = corrected(&points, &no_regional());
    assert_eq!(source, AltitudeSource::Geometric);
    let expected = 3400.0 * M_PER_FT - UNDULATION_M as f32;
    assert!(
        altitudes.iter().all(|a| (a - expected).abs() < 1e-3),
        "{altitudes:?}"
    );
}

/// Between geometric samples the true-minus-pressure offset is linear in time; beyond the ends
/// the nearest holds; a surface report sits on the terrain.
#[test]
fn gaps_take_the_offset_interpolated_in_time() {
    let mut points = vec![point(0.0, 3000.0, 3300.0), point(10.0, 3000.0, f32::NAN)];
    points.push(point(20.0, 3000.0, 3500.0));
    points.push(point(30.0, 3100.0, f32::NAN));
    points.push(surface(31.0));
    let (altitudes, _) = corrected(&points, &no_regional());
    let offset =
        |geometric_ft: f32| geometric_ft * M_PER_FT - UNDULATION_M as f32 - 3000.0 * M_PER_FT;
    let middle = 3000.0 * M_PER_FT + (offset(3300.0) + offset(3500.0)) / 2.0;
    assert!((altitudes[1] - middle).abs() < 1e-3);
    assert!((altitudes[3] - (3100.0 * M_PER_FT + offset(3500.0))).abs() < 1e-3);
    assert_eq!(altitudes[4], 300.0);
}

/// One geometric sample 150 m off its neighbours' offsets is a bad delta, and so is a stretch of
/// zeros far beyond any weather: both take the plausible offsets around them.
#[test]
fn geometric_spikes_and_zeros_are_not_plausible() {
    let mut points: Vec<_> = (0..24)
        .map(|i| point(f64::from(i) * 5.0, 3000.0, 3400.0))
        .collect();
    points[6].geometric_altitude_ft = 3400.0 + 150.0 / M_PER_FT;
    for point in &mut points[12..20] {
        point.geometric_altitude_ft = 0.0;
    }
    let (altitudes, _) = corrected(&points, &no_regional());
    assert!((altitudes[6] - altitudes[5]).abs() < 1e-3, "{altitudes:?}");
    assert!(
        altitudes[12..20]
            .iter()
            .all(|a| (a - altitudes[5]).abs() < 1e-3)
    );
}

/// A flight without geometric altitude takes the median offset of other aircraft in its cell,
/// hour and pressure band; with fewer than two aircraft there, its barometric altitude.
#[test]
fn a_flight_without_geometric_altitude_takes_the_regional_offset() {
    let geoid = Geoid::uniform(UNDULATION_M);
    let others: Vec<Vec<TracePoint>> = [40.0, 60.0, 90.0]
        .iter()
        .map(|offset_m| {
            (0..5)
                .map(|i| {
                    point(
                        f64::from(i),
                        3000.0,
                        3000.0 + (offset_m + UNDULATION_M as f32) / M_PER_FT,
                    )
                })
                .collect()
        })
        .collect();
    let traces: Vec<(&[TracePoint], GeometricDatum)> = others
        .iter()
        .map(|t| (t.as_slice(), GeometricDatum::Ellipsoid))
        .collect();
    let regional = RegionalOffsets::build(&traces, &geoid);
    let bare = [point(2.0, 3000.0, f32::NAN), point(3.0, 3010.0, f32::NAN)];
    let (altitudes, source) = corrected(&bare, &regional);
    assert_eq!(source, AltitudeSource::Regional);
    assert!(
        (altitudes[0] - (3000.0 * M_PER_FT + 60.0)).abs() < 0.01,
        "{altitudes:?}"
    );
    let alone = RegionalOffsets::build(&traces[..1], &geoid);
    let (altitudes, source) = corrected(&bare, &alone);
    assert_eq!(source, AltitudeSource::Barometric);
    assert_eq!(altitudes[0], 3000.0 * M_PER_FT);
}

/// An aircraft whose geometric altitude on the runway matches the terrain without the geoid
/// reports mean sea level; one transition decides nothing (it may be a stale reading), and where
/// the geoid is flat nothing can tell: the ellipsoid stays.
#[test]
fn the_datum_follows_the_geometric_altitude_on_the_runway() {
    let terrain_m = 380.0f32;
    let flight = |geometric_m: f32| {
        vec![
            surface(0.0),
            point(1.0, 1000.0, geometric_m / M_PER_FT),
            point(3.0, 1100.0, (geometric_m + 30.0) / M_PER_FT),
            point(600.0, 1100.0, (geometric_m + 30.0) / M_PER_FT),
            point(602.0, 1000.0, geometric_m / M_PER_FT),
            surface(603.0),
        ]
    };
    let at_terrain = |_: &TracePoint| Ok(terrain_m);
    let datum = |points: &[TracePoint], geoid: &Geoid| geometric_datum(points, geoid, at_terrain);
    let geoid = Geoid::uniform(UNDULATION_M);
    let ellipsoid = flight(terrain_m + UNDULATION_M as f32 + 5.0);
    assert_eq!(datum(&ellipsoid, &geoid), Ok(GeometricDatum::Ellipsoid));
    let sea_level = flight(terrain_m + 5.0);
    assert_eq!(datum(&sea_level, &geoid), Ok(GeometricDatum::MeanSeaLevel));
    assert_eq!(
        datum(&sea_level[..3], &geoid),
        Ok(GeometricDatum::Ellipsoid)
    );
    assert_eq!(
        datum(&sea_level, &Geoid::uniform(4.0)),
        Ok(GeometricDatum::Ellipsoid)
    );
    // The geometric sample of a transition may lie 30 s up, carried by the barometric difference.
    let mut late = flight(terrain_m + 5.0);
    late[1].geometric_altitude_ft = f32::NAN;
    late[2].geometric_altitude_ft = (terrain_m + 5.0) / M_PER_FT + 100.0;
    assert_eq!(datum(&late, &geoid), Ok(GeometricDatum::MeanSeaLevel));
}

/// The regional offset of three other aircraft at `offset_m`, each sampled at `timestamps` and
/// `barometric_ft`.
fn neighbours_at(offset_m: f32, timestamps: &[f64], barometric_ft: f32) -> RegionalOffsets {
    let geoid = Geoid::uniform(UNDULATION_M);
    let geometric_ft = barometric_ft + (offset_m + UNDULATION_M as f32) / M_PER_FT;
    let others: Vec<Vec<TracePoint>> = (0..3)
        .map(|_| {
            timestamps
                .iter()
                .map(|&t| point(t, barometric_ft, geometric_ft))
                .collect()
        })
        .collect();
    let traces: Vec<(&[TracePoint], GeometricDatum)> = others
        .iter()
        .map(|t| (t.as_slice(), GeometricDatum::Ellipsoid))
        .collect();
    RegionalOffsets::build(&traces, &geoid)
}

/// A wide-body's spoofed GNSS altitude at cruise, 600 m under the aircraft around it, lies within
/// the absolute bound but is no weather: the flight takes its neighbours' offset.
#[test]
fn an_offset_far_from_the_neighbours_is_not_plausible() {
    let cruise_ft = 36_000.0;
    let timestamps: Vec<f64> = (0..20).map(|i| f64::from(i) * 5.0).collect();
    let spoofed_ft = cruise_ft + (-600.0 + UNDULATION_M as f32) / M_PER_FT;
    let points: Vec<_> = timestamps
        .iter()
        .map(|&t| point(t, cruise_ft, spoofed_ft))
        .collect();
    let regional = neighbours_at(20.0, &timestamps, cruise_ft);
    let (altitudes, source) = corrected(&points, &regional);
    assert_eq!(source, AltitudeSource::Regional);
    let expected = cruise_ft * M_PER_FT + 20.0;
    assert!(
        altitudes.iter().all(|a| (a - expected).abs() < 0.01),
        "{altitudes:?}"
    );
}

/// An offset measured at cruise is not carried down a descent of half an hour without geometric
/// altitude: the approach takes its neighbours' offset there, or none where there is none; within
/// the reach of a plausible sample the flight's own offset still holds.
#[test]
fn an_own_offset_does_not_reach_across_a_long_gap() {
    let cruise = [
        point(0.0, 36_000.0, 36_000.0 + 300.0 / M_PER_FT),
        point(5.0, 36_000.0, 36_000.0 + 300.0 / M_PER_FT),
    ];
    let soon = point(10.0 + OWN_OFFSET_REACH_S / 2.0, 35_000.0, f32::NAN);
    let approach_times = [1_800.0, 1_810.0];
    let approach = approach_times.map(|t| point(t, 2_000.0, f32::NAN));
    let points = [cruise[0], cruise[1], soon, approach[0], approach[1]];
    let own = 300.0 - UNDULATION_M as f32;
    let (altitudes, source) = corrected(&points, &neighbours_at(15.0, &approach_times, 2_000.0));
    assert_eq!(source, AltitudeSource::Geometric);
    assert!((altitudes[2] - (35_000.0 * M_PER_FT + own)).abs() < 0.01);
    assert!(
        (altitudes[4] - (2_000.0 * M_PER_FT + 15.0)).abs() < 0.01,
        "{altitudes:?}"
    );
    let (altitudes, _) = corrected(&points, &no_regional());
    assert_eq!(altitudes[4], 2_000.0 * M_PER_FT);
}

/// Two aircraft 110 m apart are no consensus: the lower keeps its own offset rather than the
/// upper one's, and a third flight without geometric altitude there takes none.
#[test]
fn a_disagreeing_pair_is_no_regional_offset() {
    let geoid = Geoid::uniform(UNDULATION_M);
    let flight = |offset_m: f32| -> Vec<TracePoint> {
        (0..20)
            .map(|i| {
                let geometric_ft = 2_000.0 + (offset_m + UNDULATION_M as f32) / M_PER_FT;
                point(f64::from(i) * 5.0, 2_000.0, geometric_ft)
            })
            .collect()
    };
    let (lower, upper) = (flight(20.0), flight(130.0));
    let traces = [
        (lower.as_slice(), GeometricDatum::Ellipsoid),
        (upper.as_slice(), GeometricDatum::Ellipsoid),
    ];
    let regional = RegionalOffsets::build(&traces, &geoid);
    let (altitudes, source) = corrected(&lower, &regional);
    assert_eq!(source, AltitudeSource::Geometric);
    let expected = 2_000.0 * M_PER_FT + 20.0;
    assert!(
        altitudes.iter().all(|a| (a - expected).abs() < 0.01),
        "{altitudes:?}"
    );
    let bare = [point(2.0, 2_000.0, f32::NAN), point(3.0, 2_010.0, f32::NAN)];
    assert_eq!(corrected(&bare, &regional).1, AltitudeSource::Barometric);
}

/// An altitude readsb sends only as geometric (flag bit 3; field 10, where present, repeats it) is
/// its geometric altitude whatever the other aircraft's pressure offset, and lends that table no
/// offset of its own.
#[test]
fn an_altitude_sent_only_as_geometric_has_no_pressure_offset() {
    let raw = crate::aircraft::readsb::tests::gz(
        r#"{"icao":"a1b2c3","t":"C172","timestamp":0,"trace":[
            [0,50.0,14.0,1300,150.0,90.0,8,0,null,"adsr_icao",1300],
            [5,50.0,14.0,1300,150.0,90.0,8,0,null,"adsr_icao",1300],
            [10,50.0,14.0,1300,150.0,90.0,8,0,null,"adsr_icao",null]
        ]}"#,
    );
    let geometric_only = crate::aircraft::readsb::parse_trace(&raw)
        .unwrap()
        .unwrap()
        .points;
    let (altitudes, _) = corrected(
        &geometric_only,
        &neighbours_at(77.0, &[0.0, 5.0, 10.0], 1_000.0),
    );
    let expected = 1_300.0 * M_PER_FT - UNDULATION_M as f32;
    assert!(
        altitudes.iter().all(|a| (a - expected).abs() < 0.01),
        "{altitudes:?}"
    );
    let other: Vec<TracePoint> = [0.0, 5.0, 10.0]
        .map(|t| {
            point(
                t,
                1_000.0,
                1_000.0 + (20.0 + UNDULATION_M as f32) / M_PER_FT,
            )
        })
        .to_vec();
    let traces = [
        (geometric_only.as_slice(), GeometricDatum::Ellipsoid),
        (other.as_slice(), GeometricDatum::Ellipsoid),
    ];
    assert_eq!(
        RegionalOffsets::build(&traces, &Geoid::uniform(UNDULATION_M)).cells(),
        0
    );
}
