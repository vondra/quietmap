//! Tests for `countries`.

use super::*;

fn square(west: f64, south: f64, east: f64, north: f64) -> Vec<[f64; 2]> {
    vec![
        [west, south],
        [east, south],
        [east, north],
        [west, north],
        [west, south],
    ]
}

#[test]
fn node_centres_take_their_country_with_holes_edges_once_and_copies_across_the_antimeridian() {
    let degree = 1.0 / f64::from(NODES_PER_DEGREE);
    // Country A: nodes 0..4 east and 0..4 north, less a hole over node (2, 2); country B east of
    // it shares A's edge at node 4, and C sits on the far side of the antimeridian.
    let a = vec![
        square(0.0, 0.0, 4.0 * degree, 4.0 * degree),
        square(1.5 * degree, 1.5 * degree, 2.5 * degree, 2.5 * degree),
    ];
    let b = vec![square(4.0 * degree, 0.0, 6.0 * degree, 4.0 * degree)];
    let c = vec![square(-180.0, 0.0, -180.0 + 2.0 * degree, 4.0 * degree)];
    let countries = Countries::new(BTreeMap::from([
        ("A".into(), a),
        ("B".into(), b),
        ("C".into(), c),
    ]));
    assert_eq!(
        (countries.label("B"), countries.label("world")),
        (Some(2), None)
    );
    let window = Window {
        north_node: 4,
        west_node: -1,
        rows: 6,
        columns: 8,
    };
    let labels = countries.labels(window);
    let row = |r: usize| labels[r * 8..(r + 1) * 8].to_vec();
    // Latitude 4 is A's and B's northern edge: half-open, it belongs to the row above.
    assert_eq!(row(0), [0; 8]);
    assert_eq!(row(1), [0, 1, 1, 1, 1, 2, 2, 0]);
    assert_eq!(row(2), [0, 1, 1, 0, 1, 2, 2, 0]);
    assert_eq!(row(4), [0, 1, 1, 1, 1, 2, 2, 0]);
    assert_eq!(row(5), [0; 8]);
    let across = Window {
        north_node: 2,
        west_node: 180 * NODES_PER_DEGREE - 1,
        rows: 1,
        columns: 4,
    };
    assert_eq!(countries.labels(across), [0, 3, 3, 0]);
}

#[test]
fn a_diamond_labels_alike_either_way_round_and_disputed_land_has_no_country() {
    // A diamond whose side vertices lie on a node row: interpolated from the upper end, they
    // crossed one node apart in one direction of the ring and not the other.
    let (side, tip) = (0.1 / 7.0, 1.0 / f64::from(NODES_PER_DEGREE));
    let diamond = vec![
        [0.0, -tip],
        [side, 0.0],
        [0.0, tip],
        [-side, 0.0],
        [0.0, -tip],
    ];
    let reversed: Vec<_> = diamond.iter().rev().copied().collect();
    let window = Window {
        north_node: 2,
        west_node: -53,
        rows: 5,
        columns: 107,
    };
    let labels = |ring| Countries::new(BTreeMap::from([("A".into(), vec![ring])])).labels(window);
    assert_eq!(labels(diamond), labels(reversed));
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("regions.json");
    let region = |country: &str, disputed| {
        serde_json::json!({"country": country, "continent": 1, "disputed": disputed,
            "polygons": [[[[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0]]]]})
    };
    let file = serde_json::json!({"regions": [region("A", false), region("B", true)]});
    std::fs::write(&path, file.to_string()).unwrap();
    let countries = Countries::read(&path).unwrap();
    assert_eq!(
        (countries.label("A"), countries.label("B")),
        (Some(1), None)
    );
}
