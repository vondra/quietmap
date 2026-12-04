//! A walked train is conserved over its line's tracks: matched, shared among the twin tracks
//! abreast of it, cut at its evidence and allocated over its square's cross-sections, the trains
//! on the tracks at every point sum to the one train walked there.
use super::leg_matcher::LegMatcher;
use super::network::{Edge, Network};
use super::parallel_geometry::line_tokens;
use super::service::match_service;
use super::source_routes::Routes;
use super::square_intervals::Interval;
use super::topology::Piece;
use super::twin_tracks::TwinTracks;
use super::{model::RailModel, movements::Stop};
use crate::osm::geometry::{flat_dist, lonlat_to_grid};
use arrow_array::{
    ArrayRef, BooleanArray, Float32Array, Int16Array, Int32Array, Int64Array, RecordBatch,
    StringArray, UInt8Array, UInt16Array,
};
use std::collections::HashMap;
use std::sync::Arc;

const LATITUDE: f64 = -0.1;

/// A track along a parallel: its way, its offset north of the walked track (metres), its first
/// and last longitude.
type Track = (i64, f64, f64, f64);
/// A track's ref, name and traffic mode.
type Tags = (&'static str, &'static str, u8);

fn model() -> RailModel {
    serde_json::from_value(serde_json::json!({
        "network_bounds":{}, "residuals":{}, "spatial_priors":{},
        "sources":[{"id":1,"rank":1,"edition":1,"owner":"CZ","countries":["CZ"],"residual":false,"whole_line":false}],
        "type_priors":[], "usage_priors":[[80.0, 20.0], [30.0, 5.0], [0.0, 15.0], [40.0, 10.0]],
        "mainline_freight":{},
        "passenger_periods":[1,0,0], "freight_periods":[1,0,0], "urban_periods":[1,0,0],
        "regional_freight_periods":[]
    }))
    .unwrap()
}

fn latitude(offset_m: f64) -> f64 {
    LATITUDE + offset_m / 110_540.0
}

/// One train a day walked along way 1 from end to end, then cut and allocated in square
/// 256:256: each allocated row's (way, western and eastern longitude, passenger trains a day),
/// every track of ref `R`.
fn allocated(tracks: &[Track]) -> Vec<(i64, f64, f64, f64)> {
    allocated_tagged(tracks, &vec![("R", "", 0); tracks.len()])
}

/// Each track's network edge, tagged, and its topology piece.
fn network(tracks: &[Track], tags: &[Tags]) -> (Network, HashMap<(i64, i16), Piece>) {
    let mut net = Network::default();
    let mut pieces = HashMap::new();
    for (&(way, offset, west, east), &(reference, name, traffic_mode)) in tracks.iter().zip(tags) {
        let (corridor, corridor_name) = line_tokens(reference, name);
        let (a, b) = ([latitude(offset), west], [latitude(offset), east]);
        let length = flat_dist(a[0], a[1], b[0], b[1]);
        net.nodes.extend([a, b]);
        net.edges.push(Edge {
            nodes: [net.nodes.len() - 2, net.nodes.len() - 1],
            points: [a, b],
            length,
            way,
            segment: 0,
            square: [256, 256],
            extent: [0.0, length],
            rail_type: 0,
            usage: 0,
            traffic_mode,
            country: *b"CZ",
            corridor,
            corridor_name,
            traversal_only: false,
        });
        pieces.insert((way, 0i16), Piece::new(0.0, 0.0, length, vec![a, b]));
    }
    net.index();
    (net, pieces)
}

/// A claim of one passenger train a day over `from_m`..`to_m` of `way`, shared by `share`.
fn claim(way: i64, from_m: f64, to_m: f64, share: f64) -> Interval {
    Interval {
        missing_calendar_estimate: [0.0; 2],
        osm_id: way,
        segment_idx: 0,
        from_m,
        to_m,
        country: *b"CZ",
        source_id: 1,
        passenger: 1.0,
        freight: 0.0,
        passenger_status: 1,
        freight_status: 0,
        matching: 2,
        stop: 0,
        resolved_section: None,
    }
    .shared(share)
}

fn allocated_tagged(tracks: &[Track], tags: &[Tags]) -> Vec<(i64, f64, f64, f64)> {
    let (net, _) = network(tracks, tags);
    let (west, east) = (tracks[0].2, tracks[0].3);
    let stop = |id: &str, longitude: f64| Stop {
        source_id: String::new(),
        id: id.into(),
        latitude: latitude(-0.5),
        longitude,
    };
    let stops = [stop("w", west + 0.0002), stop("e", east - 0.0002)];
    let matched = match_service(
        &Routes::default(),
        &mut LegMatcher::new(&net),
        &mut TwinTracks::new(&net, &Default::default()),
        &stops,
        &[],
    );
    assert_eq!(matched.failed, 0);
    let mut intervals: HashMap<(i64, i16), Vec<Interval>> = HashMap::new();
    for passage in &matched.passages {
        intervals
            .entry((passage.way, passage.segment))
            .or_default()
            .push(claim(
                passage.way,
                passage.from.min(passage.to),
                passage.from.max(passage.to),
                passage.share,
            ));
    }
    expand(tracks, tags, &intervals)
}

/// The tracks' rows cut at `intervals` and allocated over their cross-sections in square
/// 256:256: each row's (way, western and eastern longitude, passenger trains a day).
fn expand(
    tracks: &[Track],
    tags: &[Tags],
    intervals: &HashMap<(i64, i16), Vec<Interval>>,
) -> Vec<(i64, f64, f64, f64)> {
    let (net, pieces) = network(tracks, tags);
    let ends: Vec<[(i32, i32); 2]> = tracks
        .iter()
        .map(|&(_, offset, west, east)| {
            [
                lonlat_to_grid(west, latitude(offset)),
                lonlat_to_grid(east, latitude(offset)),
            ]
        })
        .collect();
    let count = tracks.len();
    let column = |value: &dyn Fn(usize) -> i32| {
        Arc::new(Int32Array::from_iter_values((0..count).map(value))) as ArrayRef
    };
    let u8s = |value: u8| Arc::new(UInt8Array::from(vec![value; count])) as ArrayRef;
    let batch = RecordBatch::try_from_iter([
        (
            "osm_id",
            Arc::new(Int64Array::from_iter_values(tracks.iter().map(|t| t.0))) as ArrayRef,
        ),
        ("segment_idx", Arc::new(Int16Array::from(vec![0; count]))),
        ("start_gx", column(&|i| ends[i][0].0)),
        ("start_gy", column(&|i| ends[i][0].1)),
        ("end_gx", column(&|i| ends[i][1].0)),
        ("end_gy", column(&|i| ends[i][1].1)),
        (
            "length_m",
            Arc::new(Float32Array::from_iter_values(
                net.edges.iter().map(|edge| edge.length as f32),
            )),
        ),
        ("rail_type", u8s(0)),
        ("usage", u8s(0)),
        ("service", u8s(0)),
        (
            "traffic_mode",
            Arc::new(UInt8Array::from_iter_values(tags.iter().map(|t| t.2))) as ArrayRef,
        ),
        ("maxspeed", Arc::new(UInt16Array::from(vec![120; count]))),
        (
            "highspeed",
            Arc::new(BooleanArray::from(vec![false; count])),
        ),
        (
            "country_iso",
            Arc::new(UInt16Array::from(vec![u16::from_le_bytes(*b"CZ"); count])),
        ),
        (
            "ref",
            Arc::new(StringArray::from_iter_values(tags.iter().map(|t| t.0))),
        ),
        (
            "name",
            Arc::new(StringArray::from_iter_values(tags.iter().map(|t| t.1))),
        ),
    ])
    .unwrap();
    let expanded = super::write::expand_rows(
        &model(),
        &batch,
        intervals,
        &pieces,
        &Default::default(),
        crate::osm::geometry::Square { x: 256, y: 256 },
    )
    .unwrap();
    expanded
        .iter()
        .map(|row| {
            let geom = row.child.geom;
            let longitude = |gx: i32| f64::from(gx) / 2f64.powi(30) * 360.0 - 180.0;
            let (a, b) = (longitude(geom.start_gx), longitude(geom.end_gx));
            (
                row.osm_id,
                a.min(b),
                a.max(b),
                row.child.traffic.passenger.periods.iter().sum(),
            )
        })
        .collect()
}

/// The trains on the tracks of `ways` (all when empty) at `longitude`.
fn on(rows: &[(i64, f64, f64, f64)], ways: &[i64], longitude: f64) -> f64 {
    rows.iter()
        .filter(|(way, west, east, _)| {
            (ways.is_empty() || ways.contains(way)) && *west < longitude && longitude < *east
        })
        .map(|(_, _, _, trains)| trains)
        .sum()
}

/// The trains on every track at `longitude`.
fn at(rows: &[(i64, f64, f64, f64)], longitude: f64) -> f64 {
    on(rows, &[], longitude)
}

fn assert_conserved(tracks: &[Track], longitudes: &[f64]) {
    let rows = allocated(tracks);
    for &longitude in longitudes {
        let trains = at(&rows, longitude);
        assert!(
            (trains - 1.0).abs() < 1e-6,
            "{trains} trains at {longitude}: {rows:?}"
        );
    }
}

/// A third track beside the last 40 % of a double line: the train is shared three ways only
/// there, two ways before, where sharing it three ways all along left a third of it on no track.
#[test]
fn a_twin_beside_part_of_the_line_shares_only_that_part() {
    assert_conserved(
        &[
            (1, 0.0, 0.10, 0.11),
            (2, 5.6, 0.10, 0.11),
            (3, -5.6, 0.106, 0.11),
        ],
        &[0.101, 0.104, 0.107, 0.109],
    );
}

/// A twin mapped as two ways is one track: two ways each beside half the line took a third of
/// the train each, and every point carried two thirds.
#[test]
fn a_twin_split_into_ways_is_one_track() {
    assert_conserved(
        &[
            (1, 0.0, 0.10, 0.11),
            (2, 5.6, 0.10, 0.105),
            (4, 5.6, 0.105, 0.11),
        ],
        &[0.102, 0.108],
    );
}

/// A single track beside a double line all along is the line's third track: a third each.
#[test]
fn a_single_track_beside_a_double_line_takes_its_third() {
    assert_conserved(
        &[
            (1, 0.0, 0.10, 0.11),
            (2, 5.6, 0.10, 0.11),
            (3, 11.2, 0.10, 0.11),
        ],
        &[0.102, 0.108],
    );
}

/// A twin beside only the last fifth of the walked track, under a cross-section's share of its
/// length: the walked track kept the whole train while the twin's cross-section gave it half,
/// so that fifth carried one and a half trains.
#[test]
fn a_short_twin_shares_the_stretch_it_runs_beside() {
    assert_conserved(
        &[(1, 0.0, 0.10, 0.11), (2, 5.6, 0.108, 0.11)],
        &[0.103, 0.109],
    );
}

/// A track named only `Lehigh Line` beside one with ref `LEHL` and that name is the line's other
/// track: it shares the train, where it was no twin and kept the class prior beside the timetable.
#[test]
fn a_name_only_twin_of_a_ref_and_name_track_is_the_lines() {
    let rows = allocated_tagged(
        &[(1, 0.0, 0.10, 0.11), (2, 5.6, 0.10, 0.11)],
        &[("LEHL", "Lehigh Line", 0), ("", "Lehigh Line", 0)],
    );
    for longitude in [0.102, 0.108] {
        assert!((at(&rows, longitude) - 1.0).abs() < 1e-6, "{rows:?}");
    }
}

/// A freight-only third track beside a double line takes no passenger train: the double line's
/// tracks carry half each, where the freight track took a third of the train.
#[test]
fn a_freight_only_track_takes_no_passenger_share() {
    let rows = allocated_tagged(
        &[
            (1, 0.0, 0.10, 0.11),
            (2, 5.6, 0.10, 0.11),
            (3, 11.2, 0.10, 0.11),
        ],
        &[("R", "", 0), ("R", "", 0), ("R", "", 2)],
    );
    for longitude in [0.102, 0.108] {
        assert!((at(&rows, longitude) - 1.0).abs() < 1e-6, "{rows:?}");
        assert_eq!(on(&rows, &[3], longitude), 0.0, "{rows:?}");
    }
}

/// A piece of a double line's track 3 m long between two of its claims, which neither covers,
/// joins the line's other track: alone in its cross-section, a piece under 30 m read the line's
/// whole prior, 80 trains on one track beside tracks carrying one.
#[test]
fn a_sliver_between_two_claims_joins_its_lines_cross_section() {
    let tracks = [(1, 0.0, 0.10, 0.11), (2, 5.6, 0.10, 0.11)];
    let tags = [("R", "", 0); 2];
    let length = flat_dist(latitude(0.0), 0.10, latitude(0.0), 0.11);
    let middle = 0.5 * length;
    let intervals = HashMap::from([
        (
            (1, 0),
            vec![
                claim(1, 0.0, middle - 1.5, 1.0),
                claim(1, middle + 1.5, length, 1.0),
            ],
        ),
        ((2, 0), vec![claim(2, 0.0, length, 1.0)]),
    ]);
    let rows = expand(&tracks, &tags, &intervals);
    assert!(on(&rows, &[1], 0.105) < 2.0, "{rows:?}");
}
