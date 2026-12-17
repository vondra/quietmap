//! Tests for `road_junctions`.

use super::*;

/// A signal counts for the way it stands on, by the distance along it, and for no road beside
/// it (a parallel street 20 m away took +5.3 dB on its lorries) or over it on a bridge.
#[test]
fn a_row_takes_the_junction_on_its_own_way() {
    use super::super::road_slope::{WayRow, chains};
    let degrees = |metres: f64| metres / METRES_PER_DEGREE;
    let junctions = Junctions::new(0.0, [((0.0, 0.0), Junction::TrafficLights)]);
    let row = |row: usize, index: i16, from: f64, to: f64, north: f64, off_ground: bool| WayRow {
        row,
        segment_index: index,
        start: (degrees(north), degrees(from)),
        end: (degrees(north), degrees(to)),
        off_ground,
    };
    let mut ways = HashMap::new();
    ways.insert(
        1,
        vec![
            row(0, 0, -50.0, 0.0, 0.0, false),
            row(1, 1, 0.0, 150.0, 0.0, false),
        ],
    );
    ways.insert(2, vec![row(2, 0, -50.0, 50.0, 20.0, false)]);
    ways.insert(3, vec![row(3, 0, -50.0, 50.0, 0.0, true)]);
    let found = row_junctions(&chains(&mut ways), &junctions, 4);
    let (kind, distance) = found[0].unwrap();
    assert_eq!(kind, Junction::TrafficLights);
    assert!((distance - 25.0).abs() < 1e-6, "{distance}");
    assert!((found[1].unwrap().1 - 75.0).abs() < 1e-6);
    assert_eq!(found[2], None, "a parallel street");
    assert_eq!(found[3], None, "a bridge over it");
}

/// A signal 10 m before a crossing marks the crossing: the signalled road and the road across
/// it, which maps no signal, both take it by their distance to the crossing; a parallel street
/// does not.
#[test]
fn a_signal_marks_its_crossing_for_every_road_through_it() {
    use super::super::road_slope::{WayRow, chains};
    let degrees = |metres: f64| metres / METRES_PER_DEGREE;
    let junctions = Junctions::new(0.0, [((0.0, degrees(-10.0)), Junction::TrafficLights)]);
    let row = |row: usize, index: i16, from: (f64, f64), to: (f64, f64)| WayRow {
        row,
        segment_index: index,
        start: (degrees(from.1), degrees(from.0)),
        end: (degrees(to.1), degrees(to.0)),
        off_ground: false,
    };
    let mut ways = HashMap::new();
    ways.insert(
        1,
        vec![
            row(0, 0, (-50.0, 0.0), (-10.0, 0.0)),
            row(1, 1, (-10.0, 0.0), (0.0, 0.0)),
            row(2, 2, (0.0, 0.0), (50.0, 0.0)),
        ],
    );
    ways.insert(
        2,
        vec![
            row(3, 0, (0.0, -50.0), (0.0, 0.0)),
            row(4, 1, (0.0, 0.0), (0.0, 50.0)),
        ],
    );
    ways.insert(3, vec![row(5, 0, (-50.0, 20.0), (50.0, 20.0))]);
    let found = row_junctions(&chains(&mut ways), &junctions, 6);
    let distance = |row: usize| found[row].map(|(_, d)| (d * 1e6).round() / 1e6);
    assert_eq!(
        [distance(0), distance(1), distance(2)],
        [Some(30.0), Some(5.0), Some(25.0)]
    );
    assert_eq!([distance(3), distance(4)], [Some(25.0), Some(25.0)]);
    assert_eq!(found[5], None, "a parallel street");
}

/// A crossing both signalled and a roundabout's entry gives every road through it the signal,
/// whichever chain comes first: the ways' hash order decided it, so two builds of Prague's tile
/// 2212/1386 from the same inputs differed.
#[test]
fn a_tie_at_a_crossing_is_decided_by_kind_not_by_the_chains_order() {
    use super::super::road_slope::{WayRow, chains};
    let degrees = |metres: f64| metres / METRES_PER_DEGREE;
    let junctions = Junctions::new(
        0.0,
        [
            ((0.0, degrees(-10.0)), Junction::TrafficLights),
            ((0.0, 0.0), Junction::Roundabout),
        ],
    );
    let row = |row: usize, index: i16, from: (f64, f64), to: (f64, f64)| WayRow {
        row,
        segment_index: index,
        start: (degrees(from.1), degrees(from.0)),
        end: (degrees(to.1), degrees(to.0)),
        off_ground: false,
    };
    let mut ways = HashMap::new();
    ways.insert(
        1,
        vec![
            row(0, 0, (-50.0, 0.0), (-10.0, 0.0)),
            row(1, 1, (-10.0, 0.0), (0.0, 0.0)),
            row(2, 2, (0.0, 0.0), (50.0, 0.0)),
        ],
    );
    ways.insert(
        2,
        vec![
            row(3, 0, (0.0, -50.0), (0.0, 0.0)),
            row(4, 1, (0.0, 0.0), (0.0, 50.0)),
        ],
    );
    let mut both = chains(&mut ways);
    let found = row_junctions(&both, &junctions, 5);
    both.reverse();
    assert_eq!(row_junctions(&both, &junctions, 5), found);
    assert!(
        found
            .iter()
            .all(|row| row.is_some_and(|(kind, _)| kind == Junction::TrafficLights)),
        "{found:?}"
    );
}
