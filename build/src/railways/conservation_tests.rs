//! A walked train is conserved over its line's tracks: matched, shared over the corridor
//! partition (`twin_tracks`), cut at its evidence and allocated over its square's cross-sections,
//! the trains on the tracks at every point sum to the one train walked there.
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

/// A track: its way and its vertices, each an offset north of the walked track (metres) and a
/// longitude. Vertices at one place are one node: tracks meeting there meet at a switch.
pub(super) type Track = (i64, Vec<(f64, f64)>);
/// A track's ref, name and traffic mode.
pub(super) type Tags = (&'static str, &'static str, u8);
/// An allocated row: its way, western and eastern longitude, passenger trains a day.
pub(super) type Row = (i64, f64, f64, f64);

pub(super) fn straight(way: i64, offset: f64, west: f64, east: f64) -> Track {
    (way, vec![(offset, west), (offset, east)])
}

fn model() -> RailModel {
    serde_json::from_value(serde_json::json!({
        "network_bounds":{}, "residuals":{}, "spatial_priors":{},
        "sources":[
            {"id":1,"rank":1,"edition":1,"owner":"CZ","countries":["CZ"],"residual":false,"whole_line":false},
            {"id":2,"rank":1,"edition":1,"owner":"DE","countries":[],"residual":false,"whole_line":false},
            {"id":3,"rank":1,"edition":1,"owner":"CZ","countries":["CZ"],"residual":false,"whole_line":true},
            {"id":4,"rank":5,"edition":1,"owner":"","countries":[],"residual":false,"whole_line":false}
        ],
        "type_priors":[], "usage_priors":[[80.0, 20.0], [30.0, 5.0], [0.0, 15.0], [40.0, 10.0]],
        "mainline_freight":{},
        "passenger_periods":[1,0,0], "freight_periods":[1,0,0], "urban_periods":[1,0,0],
        "regional_freight_periods":[]
    }))
    .unwrap()
}

pub(super) fn point((offset, longitude): (f64, f64)) -> [f64; 2] {
    [LATITUDE + offset / 110_540.0, longitude]
}

/// Each segment of each track as a network edge, tagged, and as its topology piece.
pub(super) fn network(tracks: &[Track], tags: &[Tags]) -> (Network, HashMap<(i64, i16), Piece>) {
    let mut net = Network::default();
    let mut pieces = HashMap::new();
    let mut nodes = HashMap::<[u64; 2], usize>::new();
    for ((way, vertices), &(reference, name, traffic_mode)) in tracks.iter().zip(tags) {
        let (corridor, corridor_name) = line_tokens(reference, name);
        for (segment, pair) in vertices.windows(2).enumerate() {
            let (a, b) = (point(pair[0]), point(pair[1]));
            let ends = [a, b].map(|end| {
                *nodes.entry(end.map(f64::to_bits)).or_insert_with(|| {
                    net.nodes.push(end);
                    net.nodes.len() - 1
                })
            });
            let length = flat_dist(a[0], a[1], b[0], b[1]);
            net.edges.push(Edge {
                nodes: ends,
                points: [a, b],
                length,
                way: *way,
                segment: segment as i16,
                square: [256, 256],
                extent: [0.0, length],
                rail_type: 0,
                usage: 0,
                traffic_mode,
                country: *b"CZ",
                corridor: corridor.clone(),
                corridor_name: corridor_name.clone(),
                traversal_only: false,
            });
            pieces.insert(
                (*way, segment as i16),
                Piece::new(0.0, 0.0, length, vec![a, b]),
            );
        }
    }
    net.index();
    (net, pieces)
}

/// A claim of one passenger train a day over `from_m`..`to_m` of a piece, shared by `share`.
pub(super) fn claim(way: i64, segment: i16, from_m: f64, to_m: f64, share: f64) -> Interval {
    Interval {
        missing_calendar_estimate: [0.0; 2],
        osm_id: way,
        segment_idx: segment,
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
    .shared_passengers(share)
}

/// One train a day walked along the first track from end to end, every track of ref `R`.
fn allocated(tracks: &[Track]) -> Vec<Row> {
    allocated_tagged(tracks, &vec![("R", "", 0); tracks.len()])
}

/// One train a day walked along the first track between stops just inside its ends, its
/// passages shared over the partition, then cut and allocated in square 256:256.
fn allocated_tagged(tracks: &[Track], tags: &[Tags]) -> Vec<Row> {
    let vertices = &tracks[0].1;
    let near = |end: (f64, f64), toward: (f64, f64)| {
        (
            end.0 + 0.02 * (toward.0 - end.0),
            end.1 + 0.02 * (toward.1 - end.1),
        )
    };
    let last = vertices.len() - 1;
    allocated_between(
        tracks,
        tags,
        [
            near(vertices[0], vertices[1]),
            near(vertices[last], vertices[last - 1]),
        ],
    )
}

/// One train a day walked between stops half a metre south of the two points `stops`, its
/// passages shared over the partition, then cut and allocated in square 256:256.
fn allocated_between(tracks: &[Track], tags: &[Tags], stops: [(f64, f64); 2]) -> Vec<Row> {
    let (net, _) = network(tracks, tags);
    let stop = |id: &str, (offset, longitude): (f64, f64)| {
        let [latitude, longitude] = point((offset - 0.5, longitude));
        Stop {
            source_id: String::new(),
            id: id.into(),
            latitude,
            longitude,
        }
    };
    let stops = [stop("w", stops[0]), stop("e", stops[1])];
    let matched = match_service(
        &Routes::default(),
        &mut LegMatcher::new(&net),
        &mut TwinTracks::new(&net, crate::railways::parallel_tracks::carries_passengers),
        &stops,
        &[],
    );
    assert_eq!(matched.failed, 0);
    let mut intervals: HashMap<(i64, i16), Vec<Interval>> = HashMap::new();
    for passage in &matched.passages {
        let (from, to) = (passage.from.min(passage.to), passage.from.max(passage.to));
        intervals
            .entry((passage.way, passage.segment))
            .or_default()
            .push(claim(passage.way, passage.segment, from, to, passage.share));
    }
    expand(tracks, tags, &intervals)
}

/// The tracks' rows cut at `intervals` and allocated over their cross-sections in square
/// 256:256, each row's passenger trains.
pub(super) fn expand(
    tracks: &[Track],
    tags: &[Tags],
    intervals: &HashMap<(i64, i16), Vec<Interval>>,
) -> Vec<Row> {
    expand_traffic(tracks, tags, intervals)
        .into_iter()
        .map(|(way, west, east, traffic)| (way, west, east, traffic.passenger.periods.iter().sum()))
        .collect()
}

/// The tracks' rows cut at `intervals` and allocated in square 256:256: each row's way, western
/// and eastern longitude, and traffic.
pub(super) fn expand_traffic(
    tracks: &[Track],
    tags: &[Tags],
    intervals: &HashMap<(i64, i16), Vec<Interval>>,
) -> Vec<(i64, f64, f64, super::merge::RowTraffic)> {
    let (net, pieces) = network(tracks, tags);
    let mut segments = Vec::new();
    for ((way, vertices), tags) in tracks.iter().zip(tags) {
        for (segment, pair) in vertices.windows(2).enumerate() {
            let grid = |vertex: (f64, f64)| {
                let [latitude, longitude] = point(vertex);
                lonlat_to_grid(longitude, latitude)
            };
            segments.push((*way, segment as i16, grid(pair[0]), grid(pair[1]), *tags));
        }
    }
    let count = segments.len();
    let ints = |value: &dyn Fn(usize) -> i32| {
        Arc::new(Int32Array::from_iter_values((0..count).map(value))) as ArrayRef
    };
    let u8s = |value: u8| Arc::new(UInt8Array::from(vec![value; count])) as ArrayRef;
    let batch = RecordBatch::try_from_iter([
        (
            "osm_id",
            Arc::new(Int64Array::from_iter_values(segments.iter().map(|s| s.0))) as ArrayRef,
        ),
        (
            "segment_idx",
            Arc::new(Int16Array::from_iter_values(segments.iter().map(|s| s.1))),
        ),
        ("start_gx", ints(&|i| segments[i].2.0)),
        ("start_gy", ints(&|i| segments[i].2.1)),
        ("end_gx", ints(&|i| segments[i].3.0)),
        ("end_gy", ints(&|i| segments[i].3.1)),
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
            Arc::new(UInt8Array::from_iter_values(segments.iter().map(|s| s.4.2))),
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
            Arc::new(StringArray::from_iter_values(
                segments.iter().map(|s| s.4.0),
            )),
        ),
        (
            "name",
            Arc::new(StringArray::from_iter_values(
                segments.iter().map(|s| s.4.1),
            )),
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
            (row.osm_id, a.min(b), a.max(b), row.child.traffic)
        })
        .collect()
}

/// The trains on the tracks of `ways` (all when empty) at `longitude`.
pub(super) fn on(rows: &[Row], ways: &[i64], longitude: f64) -> f64 {
    rows.iter()
        .filter(|(way, west, east, _)| {
            (ways.is_empty() || ways.contains(way)) && *west < longitude && longitude < *east
        })
        .map(|(_, _, _, trains)| trains)
        .sum()
}

fn assert_conserved(rows: &[Row], longitudes: &[f64]) {
    for &longitude in longitudes {
        let trains = on(rows, &[], longitude);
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
    let rows = allocated(&[
        straight(1, 0.0, 0.10, 0.11),
        straight(2, 5.6, 0.10, 0.11),
        straight(3, -5.6, 0.106, 0.11),
    ]);
    assert_conserved(&rows, &[0.101, 0.104, 0.107, 0.109]);
}

/// A twin mapped as two ways, the second's first 3 m a way of its own, is one track: two ways
/// beside half the line each took a third of the train each, and a way under 30 m was no twin
/// and read its line's whole prior alone in its cross-section.
#[test]
fn a_twin_split_into_ways_and_slivers_is_one_track() {
    let rows = allocated(&[
        straight(1, 0.0, 0.10, 0.11),
        straight(2, 5.6, 0.10, 0.105),
        straight(4, 5.6, 0.105, 0.105027),
        straight(5, 5.6, 0.105027, 0.11),
    ]);
    assert_conserved(&rows, &[0.102, 0.1050135, 0.108]);
    assert!((on(&rows, &[4], 0.1050135) - 0.5).abs() < 1e-6, "{rows:?}");
}

/// A single track beside a double line all along is the line's third track: a third each.
#[test]
fn a_single_track_beside_a_double_line_takes_its_third() {
    let rows = allocated(&[
        straight(1, 0.0, 0.10, 0.11),
        straight(2, 5.6, 0.10, 0.11),
        straight(3, 11.2, 0.10, 0.11),
    ]);
    assert_conserved(&rows, &[0.102, 0.108]);
}

/// Twins beside only the walked track's last fifth, and beside 20 m of it: each shares the
/// stretch it runs beside, where the walked track kept the whole train while the twin's own
/// cross-section gave it half, and that stretch carried one and a half trains.
#[test]
fn a_short_twin_shares_the_stretch_it_runs_beside() {
    let fifth = allocated(&[straight(1, 0.0, 0.10, 0.11), straight(2, 5.6, 0.108, 0.11)]);
    assert_conserved(&fifth, &[0.103, 0.109]);
    let twenty_metres = allocated(&[
        straight(1, 0.0, 0.10, 0.11),
        straight(2, 5.6, 0.10962, 0.1098),
    ]);
    assert_conserved(&twenty_metres, &[0.103, 0.10971]);
}

/// A track named only `Lehigh Line` beside one with ref `LEHL` and that name is the line's other
/// track: it shares the train, where it was no twin and kept the class prior beside the timetable.
#[test]
fn a_name_only_twin_of_a_ref_and_name_track_is_the_lines() {
    let rows = allocated_tagged(
        &[straight(1, 0.0, 0.10, 0.11), straight(2, 5.6, 0.10, 0.11)],
        &[("LEHL", "Lehigh Line", 0), ("", "Lehigh Line", 0)],
    );
    assert_conserved(&rows, &[0.102, 0.108]);
}

/// A freight-only third track beside a double line takes no passenger train: the double line's
/// tracks carry half each, where the freight track took a third of the train.
#[test]
fn a_freight_only_track_takes_no_passenger_share() {
    let rows = allocated_tagged(
        &[
            straight(1, 0.0, 0.10, 0.11),
            straight(2, 5.6, 0.10, 0.11),
            straight(3, 11.2, 0.10, 0.11),
        ],
        &[("R", "", 0), ("R", "", 0), ("R", "", 2)],
    );
    assert_conserved(&rows, &[0.102, 0.108]);
    assert_eq!(on(&rows, &[3], 0.105), 0.0, "{rows:?}");
}

/// A passing loop leaves the walked track at one switch and rejoins it at another: it shares the
/// train wherever it runs abreast, its turnouts included, where a track meeting the walked one at
/// a switch was no twin at all and its turnouts read the line's whole prior.
#[test]
fn a_passing_loop_shares_the_train_from_switch_to_switch() {
    let rows = allocated(&[
        (
            1,
            vec![(0.0, 0.10), (0.0, 0.102), (0.0, 0.108), (0.0, 0.11)],
        ),
        (
            2,
            vec![(0.0, 0.102), (5.6, 0.1025), (5.6, 0.1075), (0.0, 0.108)],
        ),
    ]);
    assert_conserved(&rows, &[0.101, 0.1022, 0.1024, 0.105, 0.1077, 0.109]);
}

/// A third track 40 m beyond the second, beside the last 300 m, beyond the walked track's gate:
/// the walked track and the second carry half each, where the third's cross-section reached both
/// and took a third of their sum, 4/3 trains there.
#[test]
fn a_third_track_beyond_the_others_midpoints_creates_no_train() {
    let rows = allocated(&[
        straight(1, 0.0, 0.100, 0.109),
        straight(2, 40.0, 0.100, 0.109),
        straight(3, 80.0, 0.1063, 0.109),
    ]);
    assert_conserved(&rows, &[0.102, 0.107, 0.1085]);
}

/// The walked track bends 15 degrees at a vertex beside a straight twin 40 m off, toward it or
/// away: both edges map the vertex to one point of the twin, where each edge's own projection
/// stamped about 10 m of it twice (toward) or left 10 m unstamped (away).
#[test]
fn a_bend_shares_each_point_of_its_twin_once() {
    for side in [40.0, -40.0] {
        let rows = allocated(&[
            (1, vec![(0.0, 0.100), (0.0, 0.105), (30.0, 0.106)]),
            straight(2, side, 0.100, 0.106),
        ]);
        assert_conserved(&rows, &[0.1045, 0.10496, 0.10504, 0.1052]);
    }
}

/// A track whose ref and name are both `兰新线` beside one named `兰新线` alone is the line's other
/// track: dropping a name that repeated its ref left a ref to set against a name, and each track
/// read the line's whole prior.
#[test]
fn a_name_repeating_its_ref_still_pairs_with_a_name() {
    let rows = allocated_tagged(
        &[straight(1, 0.0, 0.10, 0.11), straight(2, 5.6, 0.10, 0.11)],
        &[("兰新线", "兰新线", 0), ("", "兰新线", 0)],
    );
    assert_conserved(&rows, &[0.102, 0.108]);
}

/// A track with ref `Coast` beside the walked track with ref `R1` named `Coast` is another line:
/// the walked track keeps its train, where a ref matched the other's name and the two shared it.
#[test]
fn a_ref_is_never_matched_with_a_name() {
    let rows = allocated_tagged(
        &[straight(1, 0.0, 0.10, 0.11), straight(2, 5.6, 0.10, 0.11)],
        &[("R1", "Coast", 0), ("Coast", "", 0)],
    );
    assert!((on(&rows, &[1], 0.105) - 1.0).abs() < 1e-6, "{rows:?}");
}

/// A double line without a timetable, one track cut into a 3 m piece between two long ones: every
/// piece carries half the line's prior, where a piece under 30 m stood alone in its cross-section
/// and read the whole of it, 80 trains on one track beside 40.
#[test]
fn a_short_piece_of_a_line_without_a_timetable_shares_its_prior() {
    let middle = 0.105;
    let piece = 0.000027;
    let rows = expand(
        &[
            (
                1,
                vec![
                    (0.0, 0.10),
                    (0.0, middle),
                    (0.0, middle + piece),
                    (0.0, 0.11),
                ],
            ),
            straight(2, 5.6, 0.10, 0.11),
        ],
        &[("R", "", 0); 2],
        &HashMap::new(),
    );
    for longitude in [0.102, middle + piece / 2.0, 0.108] {
        assert!((on(&rows, &[1], longitude) - 40.0).abs() < 1e-6, "{rows:?}");
    }
}

/// A twin 10 m long at 17 degrees, 40 m beside the walked track: the stretch of the walked track
/// whose feet fall on it shares the train with it, and its own claim covers it, where the share
/// was measured by one correspondence and emitted by another onto a single point, its half lost.
#[test]
fn a_short_twin_at_an_angle_carries_its_share() {
    let rows = allocated(&[
        straight(1, 0.0, 0.100, 0.101),
        (2, vec![(40.0, 0.1003), (43.0, 0.10039)]),
    ]);
    assert!((on(&rows, &[2], 0.100345) - 0.5).abs() < 1e-6, "{rows:?}");
    assert!((on(&rows, &[1], 0.10045) - 0.5).abs() < 1e-6, "{rows:?}");
}

/// A hairpin beside the line, its arms 5.6 and 11.2 m off, as one way or as two: each arm is a
/// track and takes a third, where as one way the first arm took a half and the second none.
#[test]
fn a_hairpin_beside_the_line_is_two_tracks_however_it_is_split() {
    let arms = [(5.6, 0.101), (5.6, 0.105), (11.2, 0.105), (11.2, 0.101)];
    let walked = straight(1, 0.0, 0.100, 0.106);
    for hairpin in [
        vec![(2, arms.to_vec())],
        vec![(2, arms[..3].to_vec()), (3, arms[2..].to_vec())],
    ] {
        let tracks: Vec<Track> = std::iter::once(walked.clone()).chain(hairpin).collect();
        let rows = allocated(&tracks);
        assert_conserved(&rows, &[0.102, 0.104]);
        assert!(
            (on(&rows, &[1], 0.103) - 1.0 / 3.0).abs() < 1e-6,
            "{rows:?}"
        );
    }
}

/// The walked track is one arm of a hairpin whose other arm runs 5.6 m beside it: that arm, of
/// the same way, is the line's other track and takes half, where edges of the walked way were
/// never measured and the other arm read the line's prior.
#[test]
fn a_hairpins_other_arm_beside_the_walked_one_takes_its_share() {
    let hairpin = (
        1,
        vec![(0.0, 0.100), (0.0, 0.106), (5.6, 0.106), (5.6, 0.100)],
    );
    let rows = allocated_between(&[hairpin], &[("R", "", 0)], [(0.0, 0.1002), (0.0, 0.1058)]);
    assert_conserved(&rows, &[0.102, 0.104]);
}

/// Three tracks of one line 40 m apart, the third 80 m off the first, beyond its gate: a train
/// walked over the first 400 m of the first track is shared half and half on the first two, the
/// third takes none of it and no prior beside it, and the rest of the kilometre keeps the prior a
/// third a track. The third track's row, uncut, took the prior over its whole kilometre, 146.7 of
/// 120 trains beside the train (Sol 1 of the review of 2026-12-05). Likewise three tracks 10 m
/// apart without a line number, the third beyond the 15 m gate.
#[test]
fn a_third_track_beyond_the_walked_ones_gate_adds_no_prior_beside_the_train() {
    for (offsets, tags) in [
        ([0.0, 40.0, 80.0], ("R", "", 0)),
        ([0.0, 10.0, 20.0], ("", "", 0)),
    ] {
        let tracks: Vec<Track> = (0..3)
            .map(|track| straight(track as i64 + 1, offsets[track], 0.100, 0.109))
            .collect();
        let rows = allocated_between(&tracks, &[tags; 3], [(0.0, 0.1001), (0.0, 0.1037)]);
        assert!((on(&rows, &[], 0.102) - 1.0).abs() < 1e-6, "{rows:?}");
        assert_eq!(on(&rows, &[3], 0.102), 0.0, "{rows:?}");
        let prior = on(&rows, &[], 0.106);
        assert!(prior == 0.0 || (prior - 80.0).abs() < 1e-6, "{rows:?}");
    }
}

/// A twin beside a straight track, bent at its middle and mapped as two ways, the second stored
/// the other way round: one track, so the walked train is shared half and half at the bend, where
/// the reversed way took a slot of its own there and a third (Sol 3 of the review of 2026-12-05).
#[test]
fn a_twin_stored_either_way_round_is_one_track() {
    let east = |metres: f64| 0.100 + metres / 111_320.0;
    for reversed in [false, true] {
        let second = if reversed {
            vec![(20.0, east(200.0)), (30.0, east(100.0))]
        } else {
            vec![(30.0, east(100.0)), (20.0, east(200.0))]
        };
        let tracks = vec![
            straight(1, 0.0, east(0.0), east(200.0)),
            (2, vec![(20.0, east(0.0)), (30.0, east(100.0))]),
            (3, second),
        ];
        let rows = allocated(&tracks);
        for metres in [50.0, 99.0, 101.0, 150.0] {
            assert!(
                (on(&rows, &[1], east(metres)) - 0.5).abs() < 1e-6,
                "reversed {reversed}, {metres} m: {rows:?}"
            );
        }
    }
}
