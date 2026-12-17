//! Tests for `bus_shape_match`.

use super::*;

fn shape(points: &[[f64; 2]], trips: f64) -> Shape {
    Shape {
        points: points.to_vec(),
        trips,
    }
}

/// A row 100 m east along the 50th parallel near the bounds' centre, and shapes beside it.
#[test]
fn a_shape_runs_along_a_row_within_its_distance_and_bearing_and_one_way_rows_in_their_direction() {
    let bounds = [49.99, 13.99, 50.01, 14.01];
    let frame = LocalFrame::new(bounds);
    let east_per_metre = 1.0 / frame.metres_per_degree[1];
    let north_per_metre = 1.0 / frame.metres_per_degree[0];
    let at = |east: f64, north: f64| [50.0 + north * north_per_metre, 14.0 + east * east_per_metre];
    let eastward = shape(&[at(-500.0, 10.0), at(500.0, 10.0)], 70.0);
    let westward = shape(&[at(500.0, -10.0), at(-500.0, -10.0)], 140.0);
    // 20 m off the midpoint, and across the row.
    let far = shape(&[at(-500.0, 20.0), at(500.0, 20.0)], 700.0);
    let across = shape(&[at(0.0, -300.0), at(0.0, 300.0)], 700.0);
    // 25 degrees off the bearing: along; 35 degrees: not.
    let turn = |degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        shape(
            &[at(-100.0 * cos, -100.0 * sin), at(100.0 * cos, 100.0 * sin)],
            7.0,
        )
    };
    let (gentle, steep) = (turn(25.0), turn(35.0));
    // The same shape twice through the cell counts once.
    let looping = shape(
        &[at(-50.0, 5.0), at(50.0, 5.0), at(50.0, 6.0), at(-50.0, 6.0)],
        14.0,
    );
    let index = ShapeIndex::new(
        bounds,
        vec![
            &eastward, &westward, &far, &across, &gentle, &steep, &looping,
        ],
    );
    let (start, end) = (at(-50.0, 0.0), at(50.0, 0.0));
    let close = |value: Option<f64>, expected: f64| (value.unwrap() - expected).abs() < 1e-9;
    // Two-way: eastward 10 + westward 20 + gentle 1 + looping 2 a day.
    assert!(close(index.buses_along(start, end, 0), 33.0));
    // One-way as drawn (east): eastward, gentle and looping.
    assert!(close(index.buses_along(start, end, 1), 13.0));
    // One-way against the drawn direction: westward and looping's way back.
    assert!(close(index.buses_along(start, end, 2), 22.0));
    assert_eq!(index.buses_along(start, start, 0), None);
}
