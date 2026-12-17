//! Tests for `bus`.

use super::*;

#[test]
fn a_street_carries_its_lines_buses() {
    let model = &crate::source_tables::SourceTables::test_fixture().bus_model;
    let routes = BusRoutes::parse(
        "7 6 2 0 0.0 0.0\n9 0 0 1 108.0 0.0\n10 0 0 0 0.0 18.0\n11 2 0 0 0.0 0.0\n12 400 0 0 0.0 0.0\n",
    )
    .unwrap();
    let near = |daily: Daily, (expected, expected_coaches): (f64, f64)| {
        (daily.buses - expected).abs() < 0.1 && daily.coaches == expected_coaches
    };
    // A line both ways where the service share is 1: 47.8 buses; a quarter of them at a quarter.
    assert!(near(routes.daily(model, 11, 1.0), (47.8, 0.0)));
    assert!(near(routes.daily(model, 11, 0.25), (11.95, 0.0)));
    // Three bus lines both ways and a trolleybus line: 6 + 2 x 2.75 = 11.5 line directions,
    // of whose 153.5 buses the trolleybus line runs 5.5 / 11.5.
    let mixed = routes.daily(model, 7, 1.0);
    assert!(near(mixed, (153.5, 0.0)));
    assert!((mixed.trolleybuses - mixed.buses * 5.5 / 11.5).abs() < 1e-9);
    assert_eq!(routes.daily(model, 11, 1.0).trolleybuses, 0.0);
    // A route every ten minutes runs its 108; a coach line 4 a day each way.
    assert!(near(routes.daily(model, 9, 1.0), (108.0, 4.0)));
    assert_eq!(routes.daily(model, 9, 1.0).trolleybuses, 0.0);
    assert_eq!(routes.daily(model, 8, 1.0), Daily::default());
    assert!(routes.serves(10) && !routes.serves(8));
    // A coach route every hour stays coaches, not buses.
    assert!(near(routes.daily(model, 10, 1.0), (0.0, 18.0)));
    // 400 line directions, as São Paulo's corridors list: 1,637 a day where the share is 1.
    assert!(near(routes.daily(model, 12, 1.0), (1_637.3, 0.0)));
    assert!(BusRoutes::parse("9 1 0 0 0 0\n7 1 0 0 0 0\n").is_err());
}
