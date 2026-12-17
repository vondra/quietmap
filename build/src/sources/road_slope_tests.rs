//! Tests for `road_slope`.

use super::*;

/// A lattice rising 5 m per node eastwards (one node, 1/3600 degree, is about 21 m of
/// longitude at 55 N): an eastbound way reads that slope, a westbound one its negative, a
/// bridge and a 15 m way level.
#[test]
fn slopes_follow_the_way_over_its_window() {
    let window = Window {
        north_node: 55 * 3600 + 100,
        west_node: 10 * 3600,
        rows: 200,
        columns: 200,
    };
    let mut dem = Vec::new();
    for _row in 0..200 {
        for column in 0..200u32 {
            let height = 300.0 + 5.0 * f64::from(column);
            let code = ((height + 500.0) * 5.0).round() as u16;
            dem.extend_from_slice(&code.to_le_bytes());
        }
    }
    let heights = SquareHeights { window, dem };
    let lat = 55.0 + 50.0 / 3600.0;
    let lon = |node: f64| 10.0 + node / 3600.0;
    let node_m = metres((lat, lon(0.0)), (lat, lon(1.0)));
    let row = |row: usize, index: i16, from: f64, to: f64, off_ground: bool| WayRow {
        row,
        segment_index: index,
        start: (lat, lon(from)),
        end: (lat, lon(to)),
        off_ground,
    };
    let mut ways = HashMap::new();
    ways.insert(
        1,
        vec![row(1, 1, 30.0, 40.0, false), row(0, 0, 20.0, 30.0, false)],
    );
    ways.insert(2, vec![row(2, 0, 60.0, 50.0, false)]);
    ways.insert(3, vec![row(3, 0, 20.0, 30.0, true)]);
    ways.insert(4, vec![row(4, 0, 20.0, 20.7, false)]);
    let slopes = row_slopes(&chains(&mut ways), &heights, 5);
    let expected = 100.0 * 5.0 / node_m;
    assert!(
        (slopes[0] - expected).abs() < 1e-6 * expected,
        "{slopes:?} {expected}"
    );
    assert!((slopes[1] - expected).abs() < 1e-6 * expected);
    assert!((slopes[2] + expected).abs() < 1e-6 * expected);
    assert_eq!(slopes[3], 0.0);
    assert_eq!(slopes[4], 0.0);
}

/// A flat road crossing a 50 m deep valley on a bridge: the rows that run up to the bridge
/// read the road's line across it, level, not the valley beneath the deck (-40 %); so does a
/// way that ends on the bridge, its window reaching the deck's end (-141 %).
#[test]
fn a_bridge_approach_reads_the_road_not_the_valley() {
    let window = Window {
        north_node: 55 * 3600 + 100,
        west_node: 10 * 3600,
        rows: 200,
        columns: 200,
    };
    let mut dem = Vec::new();
    for _row in 0..200 {
        for column in 0..200u32 {
            let height: f64 = if (45..=55).contains(&column) {
                250.0
            } else {
                300.0
            };
            let code = ((height + 500.0) * 5.0).round() as u16;
            dem.extend_from_slice(&code.to_le_bytes());
        }
    }
    let heights = SquareHeights { window, dem };
    let lat = 55.0 + 50.0 / 3600.0;
    let lon = |node: f64| 10.0 + node / 3600.0;
    let row = |row: usize, index: i16, from: f64, to: f64, off_ground: bool| WayRow {
        row,
        segment_index: index,
        start: (lat, lon(from)),
        end: (lat, lon(to)),
        off_ground,
    };
    let mut ways = HashMap::new();
    ways.insert(
        1,
        vec![
            row(0, 0, 40.0, 44.0, false),
            row(1, 1, 44.0, 56.0, true),
            row(2, 2, 56.0, 60.0, false),
        ],
    );
    ways.insert(
        2,
        vec![row(3, 0, 43.0, 44.0, false), row(4, 1, 44.0, 45.0, true)],
    );
    let slopes = row_slopes(&chains(&mut ways), &heights, 5);
    assert!(slopes.iter().all(|slope| slope.abs() < 1e-9), "{slopes:?}");
}
