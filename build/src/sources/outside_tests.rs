//! Tests for `outside`.

use super::*;

/// A bar mapped 2 m inside the street wall of a 20 x 12 m building (4 m from its courtyard)
/// goes 1.5 m in front of that wall; a café in the courtyard stays; a terrace on the street
/// stays; a pub 1 m from the courtyard's wall and 3 m from the back street's goes into the
/// courtyard.
#[test]
fn points_inside_a_building_go_outside_its_nearest_wall() {
    let m = 1.0 / Z30_QUANTUM_M; // at the equator
    let at = |x: f64, y: f64| ((x * m) as i32, (y * m) as i32);
    let outline: Vec<(i32, i32)> = vec![at(0.0, 0.0), at(20.0, 0.0), at(20.0, 12.0), at(0.0, 12.0)];
    let courtyard: Vec<(i32, i32)> = vec![at(8.0, 6.0), at(12.0, 6.0), at(12.0, 8.0), at(8.0, 8.0)];
    let mut placer = OutsidePlacer::new(
        vec![at(10.0, 2.0), at(10.0, 7.0), at(10.0, -4.0), at(10.0, 9.0)],
        0.0,
    );
    assert!(placer.near(at(10.0, 7.0)));
    placer.offer(vec![outline, courtyard], Some(7));
    let positions = placer.positions();
    // The bar and the pub belong to their building; the courtyard café and the terrace to none.
    assert_eq!(placer.hosts(), &[Some(7), None, None, Some(7)]);
    let metres = |p: (i32, i32)| (f64::from(p.0) / m, f64::from(p.1) / m);
    let bar = metres(positions[0]);
    assert!(
        (bar.0 - 10.0).abs() < 0.1 && (bar.1 + 1.5).abs() < 0.1,
        "{bar:?}"
    );
    assert_eq!(positions[1], at(10.0, 7.0));
    assert_eq!(positions[2], at(10.0, -4.0));
    let pub_ = metres(positions[3]);
    assert!(
        (pub_.0 - 10.0).abs() < 0.1 && (pub_.1 - 6.5).abs() < 0.1,
        "{pub_:?}"
    );
}

/// Three pavilions in a row, wall to wall, their fronts on a promenade at x = 0: a restaurant
/// mapped 1 m from the middle one's party wall and 4 m from its front goes in front of the
/// front, not into the neighbour; one in a pavilion walled in by others on every side goes in
/// front of its nearest wall all the same.
#[test]
fn a_party_wall_is_not_a_way_out() {
    let m = 1.0 / Z30_QUANTUM_M;
    let at = |x: f64, y: f64| ((x * m) as i32, (y * m) as i32);
    let pavilion = |y: f64| vec![at(0.0, y), at(15.0, y), at(15.0, y + 8.0), at(0.0, y + 8.0)];
    let mut placer = OutsidePlacer::new(vec![at(4.0, 9.0)], 0.0);
    for y in [0.0, 8.0, 16.0] {
        placer.offer(vec![pavilion(y)], None);
    }
    let metres = |p: (i32, i32)| (f64::from(p.0) / m, f64::from(p.1) / m);
    let restaurant = metres(placer.positions()[0]);
    assert!(
        (restaurant.0 + 1.5).abs() < 0.1 && (restaurant.1 - 9.0).abs() < 0.1,
        "{restaurant:?}"
    );

    let square = |x: f64, y: f64| {
        vec![
            at(x, y),
            at(x + 8.0, y),
            at(x + 8.0, y + 8.0),
            at(x, y + 8.0),
        ]
    };
    let mut enclosed = OutsidePlacer::new(vec![at(4.0, 1.0)], 0.0);
    for (x, y) in [(0.0, 0.0), (-8.0, 0.0), (8.0, 0.0), (0.0, -8.0), (0.0, 8.0)] {
        enclosed.offer(vec![square(x, y)], None);
    }
    let walled_in = metres(enclosed.positions()[0]);
    assert!(
        (walled_in.0 - 4.0).abs() < 0.1 && (walled_in.1 + 1.5).abs() < 0.1,
        "{walled_in:?}"
    );
}
