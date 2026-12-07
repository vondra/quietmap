//! The corridor partition finds a line's tracks within its gate at every latitude.
use super::*;
use crate::railways::network::distance;

/// Two tracks of one line 49 m apart running north at 68 degrees, the first's samples in a
/// degree column two away from the second's: each is the other's twin, where cells a thousandth
/// of a degree wide put the other track beyond the neighbouring cells (review of 2026-12-04).
#[test]
fn a_twin_within_the_gate_is_found_near_the_pole() {
    let mut net = Network::default();
    let east = 49.0 / (111_320.0 * 68f64.to_radians().cos());
    net.nodes = vec![
        [68.0, 20.0009],
        [68.004, 20.0009],
        [68.0, 20.0009 + east],
        [68.004, 20.0009 + east],
    ];
    for (way, a, b) in [(1, 0, 1), (2, 2, 3)] {
        let length = distance(net.nodes[a], net.nodes[b]);
        net.edges.push(Edge {
            nodes: [a, b],
            points: [net.nodes[a], net.nodes[b]],
            length,
            way,
            segment: 0,
            square: [100, 100],
            extent: [0.0, length],
            rail_type: 0,
            usage: 0,
            traffic_mode: 0,
            country: *b"NO",
            corridor: "Ofotbanen".into(),
            corridor_name: String::new(),
            traversal_only: false,
        });
    }
    net.index();
    let mut twins = TwinTracks::new(&net, crate::railways::parallel_tracks::carries_passengers);
    let pieces = twins.share(0, 0.0, 1.0);
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].twins.len(), 1);
    assert!((pieces[0].share - 0.5).abs() < 1e-12);
}

/// Two tracks of one line 22 m apart running north across the antimeridian: each is the other's
/// twin, where cells on either side of it never met.
#[test]
fn a_twin_across_the_antimeridian_is_found() {
    let mut net = Network::default();
    net.nodes = vec![
        [0.0, 179.9999],
        [0.004, 179.9999],
        [0.0, -179.9999],
        [0.004, -179.9999],
    ];
    for (way, a, b) in [(1, 0, 1), (2, 2, 3)] {
        let length = distance(net.nodes[a], net.nodes[b]);
        net.edges.push(Edge {
            nodes: [a, b],
            points: [net.nodes[a], net.nodes[b]],
            length,
            way,
            segment: 0,
            square: [100, 100],
            extent: [0.0, length],
            rail_type: 0,
            usage: 0,
            traffic_mode: 0,
            country: *b"FJ",
            corridor: "Line".into(),
            corridor_name: String::new(),
            traversal_only: false,
        });
    }
    net.index();
    let mut twins = TwinTracks::new(&net, crate::railways::parallel_tracks::carries_passengers);
    let pieces = twins.share(0, 0.0, 1.0);
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].twins.len(), 1);
}
