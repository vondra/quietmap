//! Tests for `runs`.

use super::*;

fn row(
    meets: u8,
    joins: Option<u8>,
    from: (i32, i32),
    to: (i32, i32),
    length_m: f64,
    value: f64,
) -> RunRow {
    RunRow {
        meets,
        joins,
        ends: [from, to],
        length_m,
        value,
    }
}

/// Rows meeting end to end without a switch carry their run's trains, its length-weighted
/// median: a 13 m bridge between two plain pieces of 123 takes 123 (dev4 left the whole line,
/// 369, on it at Uvaly); a third row meeting at a node (a switch) ends the run; a tram on the
/// same node is another kind.
#[test]
fn a_bridge_carries_its_runs_trains() {
    let rail = |kind: u8, from, to, length, trains| row(kind, Some(kind), from, to, length, trains);
    let rows = [
        rail(0, (0, 0), (100, 0), 100.0, 123.0),
        rail(0, (100, 0), (113, 0), 13.0, 369.0),
        rail(0, (113, 0), (213, 0), 100.0, 123.0),
        rail(0, (213, 0), (300, 0), 87.0, 80.0),
        rail(0, (213, 0), (213, 50), 50.0, 10.0),
        rail(1, (0, 0), (100, 0), 100.0, 5.0),
    ];
    let medians = run_medians(&rows);
    assert_eq!(rows[medians[1]].value, 123.0, "the bridge");
    assert_eq!(medians[0], medians[1]);
    assert_eq!((medians[3], medians[4], medians[5]), (3, 4, 5));
}

/// Ruta Nacional 40 in La Rioja: consecutive rows of one way where no road joins carry 17,400,
/// 58,222 and 200 from three sections' counts; the run carries its median, 17,400. A side road
/// meeting a node ends the run even when it carries no count, and a one-way row does not join
/// a two-way one.
#[test]
fn a_road_where_nothing_joins_carries_one_count() {
    let (counted, oneway, side) = (Some(0), Some(1), None);
    let rows = [
        row(0, counted, (0, 0), (100, 0), 100.0, 17_400.0),
        row(0, counted, (100, 0), (200, 0), 100.0, 58_222.0),
        row(0, counted, (200, 0), (300, 0), 100.0, 17_400.0),
        row(0, counted, (300, 0), (350, 0), 50.0, 200.0),
        row(0, counted, (350, 0), (450, 0), 100.0, 17_400.0),
        row(0, counted, (450, 0), (550, 0), 100.0, 9_000.0),
        row(0, side, (450, 0), (450, 80), 80.0, 0.0),
        row(0, oneway, (550, 0), (650, 0), 100.0, 4_000.0),
    ];
    let medians = run_medians(&rows);
    for index in 0..5 {
        assert_eq!(rows[medians[index]].value, 17_400.0, "row {index}");
    }
    assert_eq!((medians[5], medians[6], medians[7]), (5, 6, 7));
}
