//! Tests for `road_copies`.

use super::*;

/// Marylebone Road's pattern at 51.5° N: the service road 3 m beside the counted road with its
/// cross-section is a copy, and so is a ramp meeting it with its carriageway's count; a service
/// road with traffic of its own, a street of the same count 100 m away and the main road's
/// own rows are not.
#[test]
fn a_minor_way_beside_a_main_road_with_its_count_is_a_copy() {
    let m = 1.0 / (crate::dev4::Z30_QUANTUM_M * 51.5f64.to_radians().cos());
    let at = |x_m: f64, y_m: f64| ((x_m * m) as i32, (y_m * m) as i32);
    let row = |row, class, ends: [(f64, f64); 2], vehicles, cross_section| CountedRow {
        row,
        class,
        oneway: matches!(class, 1 | 11),
        name: String::new(),
        ends: ends.map(|(x, y)| at(x, y)),
        nodes: [2 * row as i64, 2 * row as i64 + 1],
        vehicles,
        cross_section,
    };
    let rows = [
        row(0, 1, [(0.0, 0.0), (200.0, 0.0)], 21_392.0, 42_783.0),
        row(1, 1, [(0.0, 12.0), (200.0, 12.0)], 21_391.0, 42_783.0),
        row(2, 7, [(20.0, -3.0), (180.0, -3.0)], 43_031.0, 43_031.0),
        row(3, 11, [(200.0, 12.0), (260.0, 40.0)], 21_000.0, 21_000.0),
        row(4, 7, [(20.0, -5.0), (180.0, -5.0)], 4_000.0, 4_000.0),
        row(5, 5, [(20.0, -100.0), (180.0, -100.0)], 43_000.0, 43_000.0),
    ];
    let mut copies: Vec<usize> = copied_counts(&rows, &[], 51.5).into_iter().collect();
    copies.sort_unstable();
    assert_eq!(copies, [2, 3]);
}

/// Madrid's Castellana: a side lane of the road's name 300 m from the counted carriageway
/// with its very count is a copy; one of another count, of another name, or the road going on
/// unclassified, is not.
#[test]
fn a_side_lane_with_its_roads_name_and_count_is_a_copy_wherever_it_lies() {
    let m = 1.0 / (crate::dev4::Z30_QUANTUM_M * 40.4f64.to_radians().cos());
    let at = |x_m: f64, y_m: f64| ((x_m * m) as i32, (y_m * m) as i32);
    let row = |row, class, name: &str, y_m, vehicles| CountedRow {
        row,
        class,
        oneway: false,
        name: name.into(),
        ends: [at(0.0, y_m), at(200.0, y_m)],
        nodes: [2 * row as i64, 2 * row as i64 + 1],
        vehicles,
        cross_section: vehicles,
    };
    let rows = [
        row(0, 1, "Paseo de la Castellana", 0.0, 35_989.0),
        row(1, 5, "Paseo de la Castellana", 300.0, 35_989.0),
        row(2, 5, "Paseo de la Castellana", 400.0, 12_000.0),
        row(3, 5, "Calle de Serrano", 500.0, 35_989.0),
        row(4, 9, "Paseo de la Castellana", 600.0, 35_989.0),
    ];
    assert_eq!(copied_counts(&rows, &[], 40.4), HashSet::from([1]));
}

/// Brno's Husovice tunnel at 49.2° N: a trunk in two tunnel ways, counted outside its portal
/// with 22,000 a carriageway and 44,000 both; the street over it with either count is a copy, a
/// street beside it with 5,000 is not, nor one over a tunnel whose portals carry no count.
#[test]
fn a_street_over_a_tunnel_with_the_count_at_its_portals_is_a_copy() {
    let m = 1.0 / (crate::dev4::Z30_QUANTUM_M * 49.2f64.to_radians().cos());
    let at = |x_m: f64, y_m: f64| ((x_m * m) as i32, (y_m * m) as i32);
    let row = |row, class, [x0, x1]: [f64; 2], y_m, nodes, vehicles, cross_section| CountedRow {
        row,
        class,
        oneway: class == 1,
        name: String::new(),
        ends: [at(x0, y_m), at(x1, y_m)],
        nodes,
        vehicles,
        cross_section,
    };
    let tunnel = |[x0, x1]: [f64; 2], nodes| TunnelRow {
        class: 1,
        ends: [at(x0, 0.0), at(x1, 0.0)],
        nodes,
    };
    let rows = [
        row(0, 1, [480.0, 600.0], 0.0, [3, 4], 22_000.0, 44_000.0),
        row(1, 5, [50.0, 250.0], 5.0, [10, 11], 44_000.0, 44_000.0),
        row(2, 5, [50.0, 250.0], -8.0, [12, 13], 22_000.0, 44_000.0),
        row(3, 5, [50.0, 250.0], 15.0, [14, 15], 5_000.0, 5_000.0),
        row(4, 5, [1_000.0, 1_200.0], 5.0, [16, 17], 44_000.0, 44_000.0),
    ];
    let tunnels = [
        tunnel([0.0, 300.0], [1, 2]),
        tunnel([300.0, 480.0], [2, 3]),
        tunnel([1_000.0, 1_200.0], [20, 21]),
    ];
    assert_eq!(copied_counts(&rows, &tunnels, 49.2), HashSet::from([1, 2]));
}

/// US 101 at San Francisco (37.7° N): its carriageways carry 111,500 each and 223,000 both; the
/// primary road 20 m beside them with 223,000 is a copy, as is the two-way express lane
/// between them; a primary road with a count of its own, a two-way motorway row splitting into
/// the carriageways (it touches them), a primary road bridging them with their very count and
/// the carriageways themselves are not.
#[test]
fn a_main_road_beside_a_busier_one_with_its_count_is_a_copy() {
    let m = 1.0 / (crate::dev4::Z30_QUANTUM_M * 37.7f64.to_radians().cos());
    let at = |x_m: f64, y_m: f64| ((x_m * m) as i32, (y_m * m) as i32);
    let row = |row, class, oneway, [a, b]: [(f64, f64); 2], vehicles: f64, cross_section: f64| {
        CountedRow {
            row,
            class,
            oneway,
            name: String::new(),
            ends: [at(a.0, a.1), at(b.0, b.1)],
            nodes: [2 * row as i64, 2 * row as i64 + 1],
            vehicles,
            cross_section,
        }
    };
    let rows = [
        row(0, 0, true, [(0.0, 0.0), (400.0, 0.0)], 111_500.0, 223_000.0),
        row(
            1,
            0,
            true,
            [(0.0, 20.0), (400.0, 20.0)],
            111_500.0,
            223_000.0,
        ),
        row(
            2,
            2,
            false,
            [(50.0, 40.0), (350.0, 40.0)],
            223_000.0,
            223_000.0,
        ),
        row(
            3,
            0,
            false,
            [(50.0, 10.0), (350.0, 10.0)],
            223_000.0,
            223_000.0,
        ),
        row(
            4,
            2,
            false,
            [(50.0, -25.0), (350.0, -25.0)],
            18_000.0,
            18_000.0,
        ),
        row(
            5,
            0,
            false,
            [(-200.0, 10.0), (0.0, 0.0)],
            223_000.0,
            223_000.0,
        ),
        row(
            6,
            2,
            false,
            [(200.0, -10.0), (200.0, 30.0)],
            223_000.0,
            223_000.0,
        ),
    ];
    let mut copies: Vec<usize> = copied_counts(&rows, &[], 37.7).into_iter().collect();
    copies.sort_unstable();
    assert_eq!(copies, [2, 3]);
}
