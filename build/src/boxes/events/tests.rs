//! Tests for `events`.

use super::*;
use crate::boxes::read::FLAG_DEPARTURE;
use physics::doc29::segment::{closest_points, receiver_lmax_db};
use physics::weather::{COLUMNS, ROWS, WeatherNode, encode as encode_weather};
use tiles::aircraft_events::{AircraftEvents, BANDS};
use tiles::geo::{LocalFrame, Mercator, TileId};

/// A block row's window holds every cell within the reach of a segment, whatever its course:
/// across the row, along it, short, long, beside it, a point.
#[test]
fn the_window_holds_every_cell_within_reach() {
    let cell_m = 400.0;
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % 20_000) as f64 - 6_000.0
    };
    for case in 0..20_000 {
        let start = [next(), next()];
        let end = if case % 7 == 0 {
            start
        } else {
            [next(), next()]
        };
        let reach_m = (next() + 6_000.0) / 2.0;
        let window = columns_within(start, end, reach_m, cell_m);
        for column in 0..BLOCK {
            let point = column as f64 * cell_m;
            let distance = horizontal_distance_m(
                [start[0] - point, start[1], 0.0],
                [end[0] - point, end[1], 0.0],
            );
            assert!(
                distance > reach_m || window.contains(&column),
                "{start:?} {end:?} reach {reach_m}: column {column} at {distance} outside {window:?}"
            );
        }
    }
}

/// The halo is the eight neighbours at mid latitudes and reaches further where squares are
/// narrower than the reach: 3 x 3 squares around Prague, 5 x 5 at 80 degrees north (13 km wide).
#[test]
fn the_halo_follows_the_reach_not_the_neighbours() {
    assert_eq!(squares_within_reach(Square { x: 276, y: 173 }).len(), 9);
    assert_eq!(squares_within_reach(Square { x: 276, y: 57 }).len(), 25);
    let part = [Square { x: 276, y: 173 }, Square { x: 277, y: 173 }];
    assert_eq!(halo(&part).len(), 12);
}

/// A departure passing over a cell at 600 m at night and back over it at 900 m by day, its
/// segments in its own square's file and its neighbour's: the cell counts it once, at the
/// night pass, in every band; a cell 30 km away hears nothing.
#[test]
fn a_flight_counts_once_per_cell_at_its_loudest_pass() {
    let root = std::env::temp_dir().join(format!("qm-events-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let square = Square { x: 276, y: 173 };
    let (column, row) = (4 * CELLS_PER_SIDE + 8, 3 * CELLS_PER_SIDE + 8);
    let cell = Mercator {
        x: f64::from(square.x * 8) + (column as f64 + 0.5) / CELLS_PER_SIDE as f64,
        y: f64::from(square.y * 8) + (row as f64 + 0.5) / CELLS_PER_SIDE as f64,
    };
    let frame = LocalFrame::at(cell);
    let pass = |altitude: f64, period: u8| {
        (0..40).map(move |step| {
            let north = |k: f64| -4_000.0 + 200.0 * k;
            let point = |metres: f64| {
                let (lat, lon) = frame.to_mercator([0.0, metres]).to_degrees();
                [lat, lon, altitude]
            };
            FlightSegment {
                flight_id: 0x4b_0001 << 40 | 1_767_830_400,
                callsign: *b"CSA200  ",
                designator: *b"A320",
                profile: physics::doc29::profiles_generated::profile_idx("A320"),
                period,
                flags: FLAG_DEPARTURE,
                start: point(north(f64::from(step))),
                end: point(north(f64::from(step) + 1.0)),
                pressure_altitude_m: [altitude; 2],
                speed_kt: 200.0,
                above_ground_m: altitude,
                departure_field_m: 0.0,
                ground_m: [0.0; 2],
                acceleration_ms2: None,
                ..FlightSegment::default()
            }
        })
    };
    let mut bytes = Vec::new();
    for segment in pass(600.0, 2).chain(pass(900.0, 0)) {
        shuffle::encode(&segment, &mut bytes);
    }
    for listed in [square, Square { x: 277, y: 173 }] {
        let path = root.join(format!("shuffle/{}/{}", listed.x, listed.y));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("2026-01-08.seg"), &bytes).unwrap();
    }
    let weather = WeatherTable::parse(&encode_weather(&vec![
        WeatherNode::default();
        ROWS * COLUMNS
    ]))
    .unwrap();
    let days = [(
        "2026-01-08".to_string(),
        DayRoles {
            baseline: true,
            increment: false,
        },
    )];
    let out = root.join("2026");
    let written = build_square(
        (&root.join("shuffle"), &days),
        (square, &weather),
        &root.join("no-terrain"),
        &out,
    )
    .unwrap();
    assert!(written >= 1);
    let tile = TileId::containing(cell);
    let bytes = tiles::square::read_tile(&out, tile, tiles::Kind::AircraftEvents)
        .unwrap()
        .unwrap();
    let events = AircraftEvents::parse(&bytes).unwrap();
    let heard = events.cell(column % CELLS_PER_SIDE, row % CELLS_PER_SIDE);
    // The night pass overhead: its segment over the cell, 596 m above the receiver.
    let overhead = pass(600.0, 2).nth(20).unwrap();
    let (_, emission) = emission_of(&overhead).unwrap();
    let receiver_m = RECEIVER_HEIGHT_M;
    let local = |end: [f64; 3]| {
        let [east, north] = frame.to_metres(Mercator::from_degrees(end[0], end[1]));
        [east, north, end[2] - RECEIVER_HEIGHT_M]
    };
    let closest = closest_points(local(overhead.start), local(overhead.end));
    let loudest = receiver_lmax_db(&emission, &closest, receiver_m);
    assert!(loudest > 60.0, "{loudest}");
    for (band, threshold) in heard.bands.iter().zip(EVENT_BANDS_DB) {
        let expected = if loudest >= threshold {
            (1.0, 1.0, 600, Some(*b"A320"))
        } else {
            (0.0, 0.0, 0, None)
        };
        assert_eq!(
            (
                band.per_day,
                band.night_per_day,
                band.height_m,
                band.designator
            ),
            expected,
            "{threshold} dB, the loudest {loudest:.1} dB"
        );
    }
    assert_eq!(heard.helicopters_per_day, 0.0);
    let far = TileId {
        x: square.x * 8 + 7,
        y: tile.y,
    };
    assert_eq!(
        tiles::square::read_tile(&out, far, tiles::Kind::AircraftEvents).unwrap(),
        None
    );
    std::fs::remove_dir_all(&root).unwrap();
}

const B738: [u8; 4] = *b"B738";
const DAY: (f64, f64) = (1.0 / 354.0, 1.0 / 11.0);

fn peak(lmax_db: f64, period: u8, height_m: f64) -> Peak {
    Peak {
        lmax_db,
        period,
        height_m,
    }
}

/// A flight passing a receiver twice counts once per band, at its louder moment's period and
/// height.
#[test]
fn a_flight_counts_once_at_its_loudest_moment() {
    let mut flight = FlightPeaks::new(B738, false);
    flight.add(peak(63.0, 0, 900.0), false);
    flight.add(peak(71.0, 1, 400.0), false);
    let mut counts = EventCounts::default();
    counts.add(&flight, DAY);
    for band in 0..BANDS {
        assert_eq!(counts.per_day[band], [0.0, 1.0 / 354.0, 0.0]);
        assert!((counts.mean_height_m(band) - 400.0).abs() < 1e-9);
        assert_eq!(counts.top_designator(band), Some(B738));
    }
}

/// Primary segments to 55 dB with a secondary gap fill to 65 dB: the primary counts the 50 dB
/// band at a baseline day's weight, the gap fill the 60 dB band at an increment day's; on a
/// baseline day that is no increment day the gap fill adds nothing.
#[test]
fn the_secondary_adds_only_what_the_primary_misses() {
    let mut flight = FlightPeaks::new(B738, false);
    flight.add(peak(55.0, 0, 1_000.0), false);
    flight.add(peak(65.0, 2, 700.0), true);
    let mut both = EventCounts::default();
    both.add(&flight, DAY);
    assert_eq!(both.per_day[0], [1.0 / 354.0, 0.0, 0.0]);
    assert_eq!(both.per_day[1], [0.0, 0.0, 1.0 / 11.0]);
    assert_eq!(both.flights(2), 0.0);
    let mut baseline_only = EventCounts::default();
    baseline_only.add(&flight, (1.0 / 354.0, 0.0));
    assert_eq!(baseline_only.flights(0), 1.0 / 354.0);
    assert_eq!(baseline_only.flights(1), 0.0);
}

/// A flight only the secondary provider saw weighs an increment day's 1/11, and nothing on a
/// day that is no increment day; a helicopter counts in the lowest band's helicopters only.
#[test]
fn a_secondary_flight_counts_on_increment_days() {
    let mut flight = FlightPeaks::new(*b"EC35", true);
    flight.add(peak(66.0, 0, 150.0), true);
    let mut counts = EventCounts::default();
    counts.add(&flight, DAY);
    assert_eq!(counts.flights(0), 1.0 / 11.0);
    assert_eq!(counts.flights(1), 1.0 / 11.0);
    assert_eq!(counts.helicopters, 1.0 / 11.0);
    let mut none = EventCounts::default();
    none.add(&flight, (1.0 / 354.0, 0.0));
    assert_eq!(none, EventCounts::default());
}
