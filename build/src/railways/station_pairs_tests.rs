//! Tests for `station_pairs`.

use super::*;
use crate::railways::movements::Stop;

/// A station pair between two junctions of a double line 5.6 m wide: the other track is a
/// second route as short, and the pair counts where the two run together, all of the line,
/// where a pair with a second route failed whole and its trains were lost.
#[test]
fn a_station_pair_on_a_double_line_counts_where_its_routes_run_together() {
    let mut net = Network::default();
    net.nodes = vec![[50.0, 14.899], [50.0, 14.951]];
    for latitude in [50.0, 50.00005] {
        let first = net.nodes.len();
        net.nodes
            .extend((0..=5).map(|step| [latitude, 14.9 + 0.01 * f64::from(step)]));
        for (a, b) in std::iter::once((0, first))
            .chain((first..first + 5).map(|node| (node, node + 1)))
            .chain(std::iter::once((first + 5, 1)))
        {
            let length = distance(net.nodes[a], net.nodes[b]);
            net.edges.push(Edge {
                nodes: [a, b],
                points: [net.nodes[a], net.nodes[b]],
                length,
                way: first as i64,
                segment: net.edges.len() as i16,
                square: [278, 172],
                extent: [0.0, length],
                rail_type: 0,
                usage: 0,
                traffic_mode: 0,
                country: *b"CZ",
                corridor: String::new(),
                corridor_name: String::new(),
                traversal_only: false,
            });
        }
    }
    net.index();
    let stop = |id: &str, point: [f64; 2]| Stop {
        source_id: id.into(),
        id: id.into(),
        latitude: point[0],
        longitude: point[1],
    };
    let movement = Movement {
        id: "cz/1".into(),
        source_id: 110,
        country: "CZ".into(),
        passenger: Some(10.0),
        freight: None,
        passenger_status: 2,
        freight_status: 0,
        matching: 2,
        rail_types: vec![0],
        coverage: Default::default(),
        missing_calendar_estimate: [0.0, 0.0],
        attributes: Default::default(),
        location: Location::StationPair {
            from: stop("A", net.nodes[0]),
            to: stop("B", net.nodes[1]),
        },
    };
    let matched = match_pairs(&net, &[movement]);
    // The walked route's seven edges, each kept whole.
    let kept: f64 = matched
        .edges
        .values()
        .flatten()
        .map(|(_, kept)| kept[1] - kept[0])
        .sum();
    assert!((kept - 7.0).abs() < 1e-9, "{kept} edges kept");
}

/// A station pair 4 km apart whose route runs a 7 km trunk, then one of two branches of
/// 5.1 km, parting by 1 km: 12.1 km against the 12 km bound. The pair counts on the trunk both
/// routes take, where the bound held the whole route and refused it (review of 2026-12-05).
#[test]
fn a_station_pairs_bound_holds_what_it_keeps() {
    let east = |metres: f64| metres / (111_320.0 * 45f64.to_radians().cos());
    let north = |metres: f64| metres / 110_540.0;
    let mut net = Network::default();
    let (a, j, b) = (
        [45.0, 4.0],
        [45.0, 4.0 + east(7000.0)],
        [45.0, 4.0 + east(4000.0)],
    );
    net.nodes = vec![a, j, b];
    for rise in [1050.0, -1050.0] {
        let first = net.nodes.len();
        net.nodes
            .extend([[45.0 + north(rise), j[1]], [45.0 + north(rise), b[1]]]);
        for (from, to) in [(1, first), (first, first + 1), (first + 1, 2)] {
            net.edges.push(test_edge(&net, from, to));
        }
    }
    net.edges.push(test_edge(&net, 0, 1));
    net.index();
    let stop = |id: &str, point: [f64; 2]| Stop {
        source_id: id.into(),
        id: id.into(),
        latitude: point[0],
        longitude: point[1],
    };
    let movement = Movement {
        id: "cz/2".into(),
        source_id: 110,
        country: "CZ".into(),
        passenger: Some(10.0),
        freight: None,
        passenger_status: 2,
        freight_status: 0,
        matching: 2,
        rail_types: vec![0],
        coverage: Default::default(),
        missing_calendar_estimate: [0.0, 0.0],
        attributes: Default::default(),
        location: Location::StationPair {
            from: stop("A", a),
            to: stop("B", b),
        },
    };
    let matched = match_pairs(&net, &[movement]);
    let trunk = net.edges.len() - 1;
    assert_eq!(
        matched.edges.get(&trunk).map(|kept| kept[0].1),
        Some([0.0, 1.0]),
        "{:?}",
        matched.edges.keys().collect::<Vec<_>>()
    );
}

fn test_edge(net: &Network, a: usize, b: usize) -> Edge {
    let length = distance(net.nodes[a], net.nodes[b]);
    Edge {
        nodes: [a, b],
        points: [net.nodes[a], net.nodes[b]],
        length,
        way: net.edges.len() as i64 + 1,
        segment: 0,
        square: [278, 172],
        extent: [0.0, length],
        rail_type: 0,
        usage: 0,
        traffic_mode: 0,
        country: *b"CZ",
        corridor: String::new(),
        corridor_name: String::new(),
        traversal_only: false,
    }
}

/// The station pair's bound counts the track it claims. A pair 4 km apart whose route is
/// 11.9 km of running track and a 200 m traversal-only link fits its 12 km bound, where the
/// link pushed it past; and where the nearer family's two routes part at once and leave it no
/// track, the other family's direct line is taken, where the nearer family was accepted with
/// nothing to claim (Sol 8 of the review of 2026-12-05).
#[test]
fn a_station_pairs_bound_counts_the_track_it_claims() {
    let east = |metres: f64| metres / (111_320.0 * 45f64.to_radians().cos());
    let north = |metres: f64| metres / 110_540.0;
    let (a, b) = ([45.0, 4.0], [45.0, 4.0 + east(4000.0)]);
    let pair = |from: [f64; 2], to: [f64; 2]| Movement {
        id: "cz/3".into(),
        source_id: 110,
        country: "CZ".into(),
        passenger: Some(10.0),
        freight: None,
        passenger_status: 2,
        freight_status: 0,
        matching: 2,
        rail_types: vec![0],
        coverage: Default::default(),
        missing_calendar_estimate: [0.0, 0.0],
        attributes: Default::default(),
        location: Location::StationPair {
            from: Stop {
                source_id: "A".into(),
                id: "A".into(),
                latitude: from[0],
                longitude: from[1],
            },
            to: Stop {
                source_id: "B".into(),
                id: "B".into(),
                latitude: to[0],
                longitude: to[1],
            },
        },
    };
    let mut linked = Network::default();
    linked.nodes = vec![
        a,
        [45.0 + north(4050.0), 4.0],
        [45.0 + north(4050.0), 4.0 + east(200.0)],
        [45.0 + north(4050.0), b[1]],
        b,
    ];
    for step in 0..4 {
        linked.edges.push(test_edge(&linked, step, step + 1));
    }
    linked.edges[1].traversal_only = true;
    linked.index();
    let matched = match_pairs(&linked, &[pair(a, b)]);
    assert!(matched.edges.contains_key(&0), "{:?}", matched.edges.keys());
    let mut families = Network::default();
    families.nodes = vec![
        a,
        [45.0 + north(500.0), 4.0],
        [45.0 + north(500.0), b[1]],
        b,
        [45.0 - north(500.0), 4.0],
        [45.0 - north(500.0), b[1]],
        [45.0 - north(30.0), 4.0],
        [45.0 - north(30.0), b[1]],
    ];
    for (from, to) in [(0, 1), (1, 2), (2, 3), (0, 4), (4, 5), (5, 3), (6, 7)] {
        families.edges.push(test_edge(&families, from, to));
    }
    families.edges[6].rail_type = 3;
    families.index();
    let matched = match_pairs(&families, &[pair(a, b)]);
    assert!(matched.edges.contains_key(&6), "{:?}", matched.edges.keys());
}
