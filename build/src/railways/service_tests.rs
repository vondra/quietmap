//! Tests for `service`.

use super::*;
use crate::railways::network::Edge;

fn mk_stop(id: &str, pt: [f64; 2]) -> Stop {
    Stop {
        source_id: String::new(),
        id: id.into(),
        latitude: pt[0],
        longitude: pt[1],
    }
}

fn straight_net(nodes: &[[f64; 2]]) -> Network {
    let mut net = Network::default();
    net.nodes = nodes.to_vec();
    let mut extent = 0.0;
    for i in 1..nodes.len() {
        let len = distance(nodes[i - 1], nodes[i]);
        net.edges.push(Edge {
            nodes: [i - 1, i],
            points: [nodes[i - 1], nodes[i]],
            length: len,
            way: 1,
            segment: (i - 1) as i16,
            square: [100, 100],
            extent: [extent, extent + len],
            rail_type: 0,
            usage: 0,
            traffic_mode: 0,
            country: *b"US",
            corridor: "main".into(),
            corridor_name: String::new(),
            traversal_only: false,
        });
        extent += len;
    }
    net.index();
    net
}

/// Two tracks of one line 5.6 m apart, cut at different vertices, between a junction at each
/// end: the trains walked on the nearer track run on the line, so each track carries half of
/// them over the stretch the walk took, its turnout from either junction included.
#[test]
fn a_double_track_line_carries_its_trains_on_both_tracks() {
    let mut net = Network::default();
    net.nodes = vec![[45.0, 3.999], [45.0, 4.021]]; // 0, 1: the junctions
    net.nodes
        .extend((0..3).map(|step| [45.0, 4.0 + 0.01 * f64::from(step)])); // 2-4: track A
    net.nodes
        .extend((0..4).map(|step| [45.00005, 4.0 + 0.02 / 3.0 * f64::from(step)])); // 5-8: B
    let mut extents = std::collections::HashMap::<i64, f64>::new();
    let mut track = |net: &mut Network, a: usize, b: usize, way: i64| {
        let length = distance(net.nodes[a], net.nodes[b]);
        let start = extents.entry(way).or_default();
        net.edges.push(Edge {
            nodes: [a, b],
            points: [net.nodes[a], net.nodes[b]],
            length,
            way,
            segment: net.edges.iter().filter(|edge| edge.way == way).count() as i16,
            square: [100, 100],
            extent: [*start, *start + length],
            rail_type: 0,
            usage: 0,
            traffic_mode: 0,
            country: *b"FR",
            corridor: "830000".into(),
            corridor_name: String::new(),
            traversal_only: false,
        });
        *start += length;
    };
    track(&mut net, 0, 2, 3);
    track(&mut net, 2, 3, 1);
    track(&mut net, 3, 4, 1);
    track(&mut net, 4, 1, 4);
    track(&mut net, 0, 5, 5);
    for a in 5..8 {
        track(&mut net, a, a + 1, 2);
    }
    track(&mut net, 8, 1, 6);
    net.index();
    let mut matcher = LegMatcher::new(&net);
    let mut twins = TwinTracks::new(&net, crate::railways::parallel_tracks::carries_passengers);
    let stops = [
        mk_stop("x", [44.99999, 3.9995]),
        mk_stop("y", [44.99999, 4.0205]),
    ];
    let matched = match_service(&Routes::default(), &mut matcher, &mut twins, &stops, &[]);
    assert_eq!(matched.failed, 0);
    let carried = |way: i64| {
        matched
            .passages
            .iter()
            .filter(|passage| passage.way == way)
            .map(|passage| (passage.to - passage.from).abs() * passage.share)
            .sum::<f64>()
    };
    let line = distance(net.nodes[2], net.nodes[4]);
    assert!(
        (carried(1) - line / 2.0).abs() < 1.0,
        "{} {line}",
        carried(1)
    );
    assert!(
        (carried(2) - line / 2.0).abs() < 1.0,
        "{} {line}",
        carried(2)
    );
    // Track A's vertex between its two edges cuts no edge of track B.
    let on_b = matched.passages.iter().filter(|p| p.way == 2).count();
    assert_eq!(on_b, 3);
    for passage in &matched.passages {
        assert_eq!(passage.share, 0.5, "way {}", passage.way);
    }
}

/// A track beside the walked one that a yard's polygon takes for its own carries none of the
/// trains: the yard keeps it, where a shared passage exempted it from the yard.
#[test]
fn a_yard_track_beside_the_line_takes_no_share() {
    let mut net = Network::default();
    net.nodes = vec![[45.0, 4.0], [45.0, 4.02], [45.00005, 4.0], [45.00005, 4.02]];
    for (way, a, b) in [(1, 0, 1), (3, 2, 3)] {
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
            country: *b"FR",
            corridor: String::new(),
            corridor_name: String::new(),
            traversal_only: false,
        });
    }
    net.index();
    net.yard_edges = std::collections::HashSet::from([1]);
    let stops = [
        mk_stop("x", [44.99999, 4.0005]),
        mk_stop("y", [44.99999, 4.0195]),
    ];
    let matched = match_service(
        &Routes::default(),
        &mut LegMatcher::new(&net),
        &mut TwinTracks::new(&net, crate::railways::parallel_tracks::carries_passengers),
        &stops,
        &[],
    );
    assert_eq!(matched.failed, 0);
    assert!(
        matched
            .passages
            .iter()
            .all(|passage| passage.way == 1 && passage.share == 1.0)
    );
}

#[test]
fn station_stub_checks_both_orders_and_reversal_retains_return_leg() {
    let stops = [mk_stop("a", [0.0, 0.0]), mk_stop("b", [0.0, 0.01])];
    assert!(geometry(&stops, &[[0.0, 0.0], [0.0, 0.01]]).is_empty());
    assert!(geometry(&stops, &[[0.0, 0.01], [0.0, 0.0]]).is_empty());
    assert_eq!(
        reversal_runs(&[[0.0, 0.0], [0.0, 0.01], [0.0, 0.0]]),
        vec![vec![[0.0, 0.0], [0.0, 0.01]], vec![[0.0, 0.01], [0.0, 0.0]]]
    );
}

#[test]
fn reversed_shape_orients_to_stops_and_walks_curving_track() {
    // Track bends 556 m north of the A-C chord so both edge midpoints lie 278 m off the chord
    // (> 250 m corridor gate); with only terminal stops C -> A, geometry() retains the shape,
    // unoriented slicing collapses to the chord and fails, and orient_shape walks both edges.
    let pts = [[0.0, 0.0], [0.005, 0.005], [0.0, 0.010]];
    let net = straight_net(&pts);
    let mut matcher = LegMatcher::new(&net);
    let mut twins = TwinTracks::new(&net, crate::railways::parallel_tracks::carries_passengers);
    let stops = [mk_stop("C", pts[2]), mk_stop("A", pts[0])];
    assert!(!geometry(&stops, &pts).is_empty());
    let matched = match_service(&Routes::default(), &mut matcher, &mut twins, &stops, &pts);
    assert_eq!(matched.failed, 0);
    assert_eq!(matched.passages.len(), 2);
    // Equal-cost tie on a 2-vertex segment picks reversed order via advancing_legs.
    let seg = vec![[0.0, 0.0], [0.009, 0.0]];
    let tie_stops = [mk_stop("1", [0.0036, 0.0]), mk_stop("2", [0.0018, 0.0])];
    let (oriented, _) = orient_shape(seg, &tie_stops);
    assert_eq!(oriented[0], [0.009, 0.0]);
}

#[test]
fn off_track_stop_projects_onto_oriented_shape_only_when_snap_fails() {
    let pts = [[0.0, 0.0], [0.0, 0.004], [0.0, 0.008]];
    let net = straight_net(&pts);
    let mut matcher = LegMatcher::new(&net);
    let mut twins = TwinTracks::new(&net, crate::railways::parallel_tracks::carries_passengers);
    // First stop lies 450 m north of track (> 300 m snap gate), second stop is on track.
    let stops = [mk_stop("off", [0.0041, 0.0005]), mk_stop("on", pts[2])];
    let matched = match_service(&Routes::default(), &mut matcher, &mut twins, &stops, &pts);
    assert_eq!(matched.failed, 0);
    assert_eq!(matched.passages.len(), 2);
}
