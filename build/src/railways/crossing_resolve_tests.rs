//! Tests for `crossing_resolve`.

use super::*;

/// A crossing whose total is its timetabled passenger trains, summed another way: the freight
/// left is a floating residue (0.1 + 0.2 - 0.3), which is no train, where it was emitted and
/// fell under the sources' floor (review of 2026-12-05). Both ways the freight is the rest:
/// beside a winning timetable, and beside a counted passenger figure in measured periods.
#[test]
fn a_freight_rest_that_is_a_floating_residue_is_no_train() {
    let total = 0.1 + 0.2;
    let totals = |has_measured| LineTotals {
        total_periods: [total, 0.0, 0.0],
        total_daily: total,
        has_measured,
        known_pax_floor: 0.0,
        has_explicit_pax: false,
        pax_shares: [1.0, 0.0, 0.0],
        frt_shares: [0.7, 0.2, 0.1],
    };
    let timetable = CategoryFlow {
        periods: [0.3, 0.0, 0.0],
        missing_calendar_estimate: [0.0; 3],
        status: STATUS_ESTIMATED,
        source_id: 2079,
        matching: 2,
        stop: 0,
    };
    let beside_timetable =
        resolve_window_line_traffic(&[], &totals(false), 0.0, true, 111, Some(timetable), None);
    assert_eq!(beside_timetable.freight.periods, [0.0; 3]);
    let counted = AggregatedFlow {
        measured_periods: [total, 0.0, 0.0],
        unsplit_daily: 0.0,
        total,
        measured_passenger: Some(0.3),
        passenger_cap: None,
        obs_tracks: 1,
    };
    let beside_count =
        resolve_window_line_traffic(&[counted], &totals(true), 0.0, true, 111, None, None);
    assert_eq!(beside_count.freight.periods, [0.0; 3]);
}
