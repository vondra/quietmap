//! Tests for `shuffle`.

use super::*;

#[test]
fn a_record_reads_back_as_written() {
    let segment = FlightSegment {
        flight_id: 0x4b_1234 << 40 | 1_756_700_000,
        callsign: *b"CSA100  ",
        designator: *b"A320",
        profile: 10,
        source_id: 1,
        period: 2,
        flags: 5,
        start: [50.1_f32 as f64, 14.25_f32 as f64, 812.5],
        end: [50.2_f32 as f64, 14.5_f32 as f64, 900.25],
        pressure_altitude_m: [800.0, 890.0],
        speed_kt: 160.0,
        above_ground_m: 500.0,
        departure_field_m: f64::NAN,
        ground_m: [312.0, 330.5],
        acceleration_ms2: Some(0.625),
    };
    let mut bytes = Vec::new();
    encode(&segment, &mut bytes);
    assert_eq!(bytes.len(), RECORD_BYTES);
    let read = decode(&bytes);
    assert!(read.departure_field_m.is_nan());
    assert_eq!(
        FlightSegment {
            departure_field_m: 0.0,
            ..read
        },
        FlightSegment {
            departure_field_m: 0.0,
            ..segment
        }
    );
}

#[test]
fn a_segment_goes_to_every_square_its_box_meets() {
    let scope: HashSet<Square> = [Square { x: 276, y: 173 }, Square { x: 277, y: 173 }].into();
    // Prague's square 276/173 spans 14.0625-14.765625 E; this one crosses into 277/173.
    let segment = |lon0: f64, lon1: f64| FlightSegment {
        start: [50.0, lon0, 500.0],
        end: [50.0, lon1, 500.0],
        ..FlightSegment::default()
    };
    assert_eq!(
        squares_of(&segment(14.3, 14.4), &scope),
        vec![Square { x: 276, y: 173 }]
    );
    let mut both = squares_of(&segment(14.7, 14.8), &scope);
    both.sort();
    assert_eq!(
        both,
        vec![Square { x: 276, y: 173 }, Square { x: 277, y: 173 }]
    );
    assert!(squares_of(&segment(10.0, 10.1), &scope).is_empty());
}

/// A long segment's box walked by its cells (under a world scope) and by the scope's squares
/// (under a scope smaller than the box) finds the same squares, so which walk runs never
/// changes a shuffle: an oceanic gap and a hop over the antimeridian.
#[test]
fn a_box_walked_by_cells_or_by_scope_finds_the_same_squares() {
    let world: HashSet<Square> = (0..512)
        .flat_map(|x| (0..512).map(move |y| Square { x, y }))
        .collect();
    for (start, end) in [
        ([50.0, -30.0], [45.0, -27.0]),
        ([65.0, 179.9], [65.5, -179.9]),
    ] {
        let segment = FlightSegment {
            start: [start[0], start[1], 0.0],
            end: [end[0], end[1], 0.0],
            ..FlightSegment::default()
        };
        let mut by_cells = squares_of(&segment, &world);
        by_cells.sort();
        assert!(by_cells.len() > 16);
        // Two squares fewer than the box, and one outside it.
        let smaller: HashSet<Square> = by_cells[2..]
            .iter()
            .copied()
            .chain([Square { x: 0, y: 0 }])
            .collect();
        let mut by_scope = squares_of(&segment, &smaller);
        by_scope.sort();
        assert_eq!(by_scope, by_cells[2..]);
    }
}

/// A shuffle holds one scope: rerun with another it refuses, and the boxes and events refuse
/// squares it does not hold (Codex, review of r055: a shuffle made without the halo would read
/// as one with it).
#[test]
fn a_shuffle_holds_one_scope() {
    let out = std::env::temp_dir().join(format!("qm-shuffle-scope-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let window = Window {
        baseline_days: vec!["2026-01-08".into()],
        increment_days: Vec::new(),
    };
    let prague = Square { x: 276, y: 173 };
    let segments = out.join("no-segments");
    shuffle(&segments, &window, &[prague].into(), &out).unwrap();
    shuffle(&segments, &window, &[prague].into(), &out).unwrap();
    let wider: HashSet<Square> = [prague, Square { x: 277, y: 173 }].into();
    assert!(shuffle(&segments, &window, &wider, &out).is_err());
    assert!(holds(&out, &[prague]).is_ok());
    assert!(holds(&out, &[Square { x: 277, y: 173 }]).is_err());
    std::fs::remove_dir_all(&out).unwrap();
}

/// Boxes start only from the window's exact days and roles: a day the shuffle has not written,
/// or one written in another role, stops them.
#[test]
fn boxes_need_every_day_of_the_window() {
    let out = std::env::temp_dir().join(format!("qm-shuffle-days-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(out.join("days")).unwrap();
    let window = Window {
        baseline_days: vec!["2026-01-08".into(), "2026-01-22".into()],
        increment_days: vec!["2026-01-22".into()],
    };
    std::fs::write(out.join("days/2026-01-08"), "baseline \n").unwrap();
    assert!(window_days(&out, &window).is_err());
    std::fs::write(out.join("days/2026-01-22"), "baseline \n").unwrap();
    assert!(window_days(&out, &window).is_err());
    std::fs::write(out.join("days/2026-01-22"), "baseline increment\n").unwrap();
    let days = window_days(&out, &window).unwrap();
    assert_eq!(days.len(), 2);
    std::fs::remove_dir_all(&out).unwrap();
}
