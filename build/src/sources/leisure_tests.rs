//! Tests for `leisure`.

use super::*;

fn emission(row: &LeisureRow) -> Option<(SoundPower, f64)> {
    row_emission(
        row,
        &crate::source_tables::SourceTables::test_fixture().ranges,
    )
}

fn node(class: u8) -> LeisureRow {
    LeisureRow {
        osm_kind: "node".into(),
        osm_id: 1,
        centroid: (1 << 29, 1 << 29),
        class,
        name: String::new(),
        ring: Vec::new(),
        area_m2: None,
        is_line: false,
        tags: Tags::new(),
    }
}

/// A padel node is the reference court: active 90 minus 9 dB of season and duty, 81 dB(A).
#[test]
fn a_node_is_its_class_reference_footprint_and_a_line_is_no_area() {
    let (sound, area_m2) = emission(&node(PADEL)).unwrap();
    assert_eq!(area_m2, 200.0);
    assert!((sound.day_dba - 81.0).abs() < 0.2);
    let (x, y) = (1 << 29, 1 << 29);
    let chain = vec![(x, y), (x + 20_000, y + 20_000), (x, y + 30_000)];
    let line = LeisureRow {
        is_line: true,
        ring: chain,
        ..node(PITCH)
    };
    assert_eq!(emission(&line), emission(&node(PITCH)));
}

#[test]
fn motorsport_unknown_and_roofed_ranges_are_silent() {
    assert_eq!(emission(&node(MOTORSPORT)), None);
    assert_eq!(emission(&node(ARTIFICIAL_TURF_PITCH + 1)), None);
    let roofed = LeisureRow {
        tags: parse_tags(r#"{"indoor":"yes"}"#),
        ..node(SHOOTING)
    };
    assert_eq!(emission(&roofed), None);
    let archery = LeisureRow {
        tags: parse_tags(r#"{"shooting":"archery"}"#),
        ..node(SHOOTING)
    };
    assert_eq!(emission(&archery), None);
    let (range, area_m2) = emission(&node(SHOOTING)).unwrap();
    assert!((range.day_dba - 110.0).abs() < 0.05 && area_m2 == 10_000.0);
}

/// A Prague villa street's strip (69.1 dB(A) by day, 69 movements a day) is heard in its
/// movements, 4 s each at a movement's power in every period; a rifle range in its 55 shots a
/// day, a second each by day; a grass pitch in use, 4 h of the week's 84 by day for 40 weeks,
/// and a court an eighth of the day, their uses uncounted.
#[test]
fn parking_movements_shots_and_play_are_heard_as_events() {
    let mut strip = leisure_sound_power(CAR_PARK_STREET, 411.0).unwrap();
    strip.day_dba = 69.1;
    let (movements, duty) = heard_of(CAR_PARK_STREET, &strip, 69.0);
    let movements = movements.unwrap();
    assert!((movements.iter().sum::<f64>() - 69.0).abs() < 0.02);
    for period in 0..3 {
        let seconds = duty[period] * PERIOD_HOURS[period] * 3_600.0 / movements[period];
        assert!((seconds - 4.0).abs() < 0.1, "period {period}: {seconds} s");
    }
    let (range, _) = emission(&node(SHOOTING)).unwrap();
    let (shots, duty) = heard_of(SHOOTING, &range, 0.0);
    let shots = shots.unwrap();
    assert!((shots[0] - 20_000.0 / 365.0).abs() < 0.01 && shots[1] + shots[2] < 0.001);
    assert!((duty[0] * PERIOD_HOURS[0] * 3_600.0 / shots[0] - 1.0).abs() < 0.01);
    let (pitch, _) = emission(&node(PITCH)).unwrap();
    let (uses, duty) = heard_of(PITCH, &pitch, 0.0);
    let played = 4.0 * 40.0 / (84.0 * 52.0);
    assert!(
        uses.is_none() && (duty[0] - played).abs() < 0.001,
        "{duty:?}"
    );
    assert!(duty[2] < 0.001);
    let (court, _) = emission(&node(TENNIS)).unwrap();
    let (_, duty) = heard_of(TENNIS, &court, 0.0);
    assert!((duty[0] - 0.126).abs() < 0.001, "{duty:?}");
}

/// A lot carries no more movements than the trip ends around it: 100 a day shared by 50
/// spaces are 2 a space, 0.29 of the car-park rate; a lot nobody's trips end near is silent.
#[test]
fn a_lot_carries_the_trip_ends_around_it() {
    let cell = |row: usize, column: usize| row * GRID_SIDE + column;
    let mut trip_ends = vec![0.0; GRID_SIDE * GRID_SIDE];
    trip_ends[cell(10, 10)] = 100.0;
    let mut lots = ParkingBudget::new(trip_ends);
    lots.spaces[cell(10, 11)] = 50.0;
    lots.spaces[cell(40, 40)] = 50.0;
    let share = lots.share((10, 11));
    assert!(
        (share - 2.0 / PARKING_MOVEMENTS_PER_SPACE_DAY).abs() < 1e-9,
        "{share}"
    );
    assert_eq!(lots.share((40, 40)), 0.0);
}

/// Each trip end parks once: of 100 a day at a block of flats, where 55 % of the cars park on
/// the street, the street strips take 55 and the lots the other 45, not all 100 again; of 100
/// at houses the street takes 15 and the lots none, the rest parking on the plots.
#[test]
fn a_trip_end_parks_on_the_street_in_a_lot_or_on_its_plot_once() {
    let (street, lots) =
        ParkingBudget::street_and_lots(&[100.0, 100.0], &[[0.55, 0.45], [0.15, 0.0]]);
    for (budget, expected) in [(&street, [55.0, 15.0]), (&lots, [45.0, 0.0])] {
        assert_eq!(budget.trip_ends.len(), 2);
        for (got, want) in budget.trip_ends.iter().zip(expected) {
            assert!((got - want).abs() < 1e-4, "{:?}", budget.trip_ends);
        }
    }
}

/// A mapped terrace 10 m from a cafe is the cafe's (its guests are the people converter's); one
/// 100 m away, or beside a cafe tagged with no outdoor seating, stands alone.
#[test]
fn a_terrace_beside_a_venue_is_the_venues() {
    let venues = Venues::parse("50\t14\tcafe\tyes\t0\t\t\n50\t14.01\tcafe\tno\t0\t\t\n").unwrap();
    let (gx, gy) = crate::dev4::degrees_to_z30(50.0, 14.0);
    let square = Square::of_z30(gx, gy);
    let north = |metres: f64| (50.0 + metres / 111_195.0, 14.0);
    assert!(terrace_of_a_venue(&venues, square, north(10.0)));
    assert!(!terrace_of_a_venue(&venues, square, north(100.0)));
    // Beside a cafe that seats nobody outside the terrace is its own crowd.
    assert!(!terrace_of_a_venue(
        &venues,
        square,
        (50.0 + 10.0 / 111_195.0, 14.01)
    ));
}
