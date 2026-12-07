//! A line's count shared over its cross-sections sums to the line's count wherever its tracks
//! begin, end or run beyond each other's gates: priors, freight and a neighbour's timetable alike.
use super::conservation_tests::{Row, Track, claim, expand, expand_traffic, on, straight};
use super::square_intervals::Interval;
use crate::osm::geometry::flat_dist;
use std::collections::HashMap;

/// Two 1 km tracks 40 m apart and a third 40 m beyond the second beside the last 300 m.
fn three_tracks() -> [Track; 3] {
    [
        straight(1, 0.0, 0.100, 0.109),
        straight(2, 40.0, 0.100, 0.109),
        straight(3, 80.0, 0.1063, 0.109),
    ]
}

/// A track's metres along its single piece.
fn length(track: &Track) -> f64 {
    let [(_, west), (_, east)] = [track.1[0], track.1[1]];
    flat_dist(-0.1, west, -0.1, east)
}

/// Rows of freight trains: way, western and eastern longitude, freight trains a day.
fn freight_rows(tracks: &[Track], intervals: &HashMap<(i64, i16), Vec<Interval>>) -> Vec<Row> {
    expand_traffic(tracks, &vec![("R", "", 0); tracks.len()], intervals)
        .into_iter()
        .map(|(way, west, east, traffic)| (way, west, east, traffic.freight.periods.iter().sum()))
        .collect()
}

/// The three tracks with no timetable: each point carries the line's prior of 80 once, a third a
/// track beside the third track, where its cross-section reached both others and the overlap read
/// 80/2 + 80/2 + 80/3.
#[test]
fn a_third_track_beyond_the_others_midpoints_adds_no_prior() {
    let rows = expand(&three_tracks(), &[("R", "", 0); 3], &HashMap::new());
    for longitude in [0.102, 0.1085] {
        assert!((on(&rows, &[], longitude) - 80.0).abs() < 1e-6, "{rows:?}");
    }
}

/// Twenty freight trains counted on the first of the three tracks: the line carries twenty at
/// every point, where the third track took a third of them over half for each of the others.
#[test]
fn a_third_track_beyond_the_others_midpoints_adds_no_freight() {
    let tracks = three_tracks();
    let mut freight = claim(1, 0, 0.0, length(&tracks[0]), 1.0);
    freight.matching = 2;
    freight.passenger = 0.0;
    freight.passenger_status = 0;
    freight.freight = 20.0;
    freight.freight_status = 1;
    let rows = freight_rows(&tracks, &HashMap::from([((1, 0), vec![freight])]));
    for longitude in [0.102, 0.1085] {
        assert!((on(&rows, &[], longitude) - 20.0).abs() < 1e-6, "{rows:?}");
    }
}

/// A 20 m piece of the line beside the end of a 1 km track without a timetable: both carry half
/// the prior there, where the short piece took half and the long track kept the whole, 120 of 80.
#[test]
fn a_short_piece_beside_a_long_track_shares_its_prior() {
    let rows = expand(
        &[
            straight(1, 0.0, 0.100, 0.109),
            straight(2, 5.6, 0.10882, 0.109),
        ],
        &[("R", "", 0); 2],
        &HashMap::new(),
    );
    assert!((on(&rows, &[], 0.10891) - 80.0).abs() < 1e-6, "{rows:?}");
    assert!((on(&rows, &[], 0.104) - 80.0).abs() < 1e-6, "{rows:?}");
    // Each half is its track's own, so that the run of the long track, its 980 m alone carrying
    // 80, does not put the 80 back beside the short piece (review of 2026-12-05).
    let traffic = expand_traffic(
        &[
            straight(1, 0.0, 0.100, 0.109),
            straight(2, 5.6, 0.10882, 0.109),
        ],
        &[("R", "", 0); 2],
        &HashMap::new(),
    );
    for (way, west, east, flows) in traffic {
        let halved = way == 2 || west > 0.1087;
        for flow in [flows.passenger, flows.freight] {
            let own = flow.matching & super::encode::MATCHING_SHARED_BY_TRACKS != 0;
            assert_eq!(own, halved, "way {way} {west}..{east}: {flow:?}");
        }
    }
}

/// A neighbour's timetable of 200 trains, shared half and half on the first two tracks by the
/// partition: the third track beyond them carries none of it, where its cross-section summed the
/// halves and took a third, 4/3 of the trains beside it.
#[test]
fn a_neighbours_timetable_shared_by_the_partition_is_not_shared_again() {
    let tracks = three_tracks();
    let foreign = |way: i64| {
        let mut half = claim(way, 0, 0.0, length(&tracks[0]), 0.5);
        half.country = *b"DE";
        half.source_id = 2;
        half.passenger *= 200.0;
        half
    };
    let rows = expand(
        &tracks,
        &[("R", "", 0); 3],
        &HashMap::from([((1, 0), vec![foreign(1)]), ((2, 0), vec![foreign(2)])]),
    );
    for longitude in [0.102, 0.1085] {
        assert!((on(&rows, &[], longitude) - 200.0).abs() < 1e-6, "{rows:?}");
    }
}

/// Twenty freight trains of a station pair walked on the first of the three tracks, shared by the
/// freight trains' partition: the line carries twenty at every point, where the walked track kept
/// them for its cross-section to divide and the third track took a third over the others' halves.
#[test]
fn a_station_pairs_freight_is_shared_once() {
    use super::twin_tracks::TwinTracks;
    let tracks = three_tracks();
    let (net, _) = super::conservation_tests::network(&tracks, &[("R", "", 0); 3]);
    let mut freight_twins = TwinTracks::new(&net, super::parallel_tracks::carries_freight);
    let mut intervals: HashMap<(i64, i16), Vec<Interval>> = HashMap::new();
    for piece in freight_twins.share(0, 0.0, 1.0) {
        let walked = piece
            .walked
            .then_some((0, piece.from, piece.to))
            .into_iter();
        let stretches = piece
            .twins
            .iter()
            .map(|stretch| (stretch.edge, stretch.from, stretch.to));
        for (edge, from, to) in walked.chain(stretches) {
            let track = &net.edges[edge];
            let (from, to) = (from.min(to) * track.length, from.max(to) * track.length);
            let mut claim = claim(track.way, 0, from, to, 1.0);
            claim.passenger_status = 0;
            claim.freight = 20.0;
            claim.freight_status = 1;
            intervals
                .entry((track.way, 0))
                .or_default()
                .push(claim.shared_freight(piece.share));
        }
    }
    let rows = freight_rows(&tracks, &intervals);
    for longitude in [0.102, 0.1085] {
        assert!((on(&rows, &[], longitude) - 20.0).abs() < 1e-6, "{rows:?}");
    }
}

/// A main track and a short same-line twin at an angle whose feet reach the main while the main's
/// never reach it: both answer alike, so the line carries its prior of 80 once beside the twin,
/// where the twin took 40 and the main kept 80 (Sol 3 of the review of 2026-12-05).
#[test]
fn a_short_twin_at_an_angle_and_the_main_answer_alike() {
    let east = |metres: f64| 0.100 + metres / 111_320.0;
    let rows = expand(
        &[
            straight(1, 0.0, east(0.0), east(100.0)),
            (2, vec![(40.0, east(95.0)), (43.0, east(105.0))]),
        ],
        &[("R", "", 0); 2],
        &HashMap::new(),
    );
    assert!((on(&rows, &[], east(97.0)) - 80.0).abs() < 1e-6, "{rows:?}");
}

/// Three tracks of one line 40 m apart, the last beginning 300 m into the others: the cut where it
/// begins reaches the first track in either order of the rows, two tracks away, where cuts carried
/// from track to track a fixed number of rounds reached it in one order and not the other (Sol 7
/// of the review of 2026-12-05).
#[test]
fn cuts_reach_every_track_whatever_the_row_order() {
    let tracks: Vec<Track> = (0..3)
        .map(|track| {
            let west = if track == 2 { 0.1027 } else { 0.100 };
            straight(track as i64 + 1, 40.0 * track as f64, west, 0.109)
        })
        .collect();
    let sorted = |mut rows: Vec<Row>| {
        let mut rows: Vec<(i64, i64, i64, i64)> = rows
            .drain(..)
            .map(|(way, west, east, trains)| {
                let round = |value: f64| (value * 1e6).round() as i64;
                (way, round(west), round(east), round(trains))
            })
            .collect();
        rows.sort_unstable();
        rows
    };
    let reversed: Vec<Track> = tracks.iter().rev().cloned().collect();
    let tags = [("R", "", 0); 3];
    let rows = expand(&tracks, &tags, &HashMap::new());
    assert_eq!(
        sorted(rows.clone()),
        sorted(expand(&reversed, &tags, &HashMap::new()))
    );
    assert!((on(&rows, &[1], 0.101) - 40.0).abs() < 1e-6, "{rows:?}");
    assert!(
        (on(&rows, &[1], 0.105) - 80.0 / 3.0).abs() < 1e-6,
        "{rows:?}"
    );
}

/// A timetabled main track and a 40 m turnout of the same line leaving it at 25 degrees: the
/// turnout takes no prior beside the timetable, where it read the line's 80 on top of it (Grok 2
/// of the review of 2026-12-05).
#[test]
fn a_steep_turnout_of_a_timetabled_line_takes_no_prior() {
    let east = |metres: f64| 0.100 + metres / 111_320.0;
    let tracks = [
        (
            1,
            vec![(0.0, east(0.0)), (0.0, east(400.0)), (0.0, east(800.0))],
        ),
        (2, vec![(0.0, east(400.0)), (17.0, east(436.25))]),
    ];
    let mut timetable = claim(1, 0, 0.0, 400.0, 1.0);
    timetable.passenger = 30.0;
    let mut beyond = claim(1, 1, 0.0, 400.0, 1.0);
    beyond.passenger = 30.0;
    let rows = expand(
        &tracks,
        &[("R", "", 0); 2],
        &HashMap::from([((1, 0), vec![timetable]), ((1, 1), vec![beyond])]),
    );
    assert_eq!(on(&rows, &[2], east(420.0)), 0.0, "{rows:?}");
    assert!(
        (on(&rows, &[1], east(420.0)) - 30.0).abs() < 1e-6,
        "{rows:?}"
    );
}

/// Four tracks of one line 40 m apart without a timetable: each point carries the line's prior of
/// 80 once, a quarter a track, where sections bounded to 100 m of their points held three tracks
/// at the outer tracks and four at the inner, 93.3 trains (Sol 1 of the review of 2026-12-05).
#[test]
fn four_tracks_of_a_line_carry_its_prior_once() {
    let tracks: Vec<Track> = (0..4)
        .map(|track| straight(track as i64 + 1, 40.0 * track as f64, 0.100, 0.109))
        .collect();
    let rows = expand(&tracks, &[("R", "", 0); 4], &HashMap::new());
    assert!((on(&rows, &[], 0.104) - 80.0).abs() < 1e-6, "{rows:?}");
    assert!((on(&rows, &[1], 0.104) - 20.0).abs() < 1e-6, "{rows:?}");
}

/// One passenger train a day over the first `to_m` of the first pieces of the first two tracks,
/// half on each, as the corridor partition shares it.
fn half_and_half(to_m: [f64; 2]) -> HashMap<(i64, i16), Vec<Interval>> {
    HashMap::from([
        ((1, 0), vec![claim(1, 0, 0.0, to_m[0], 0.5)]),
        ((2, 0), vec![claim(2, 0, 0.0, to_m[1], 0.5)]),
    ])
}

/// The train over the first 400 m of the first two of four tracks of a line 40 m apart: the other
/// two take no prior beside it, and the rest of the line keeps its prior of 80, where a claim's
/// ends carried one track beside missed the fourth, which took a third of the prior over its whole
/// kilometre, beside the train too (Grok 1, Sol 2 of the review of 2026-12-05). Likewise four
/// tracks 10 m apart without a line number.
#[test]
fn a_fourth_track_takes_no_prior_beside_the_train() {
    for (spacing, tags) in [(40.0, ("R", "", 0)), (10.0, ("", "", 0))] {
        let tracks: Vec<Track> = (0..4)
            .map(|track| straight(track as i64 + 1, spacing * track as f64, 0.100, 0.109))
            .collect();
        let rows = expand(&tracks, &[tags; 4], &half_and_half([400.0; 2]));
        assert!((on(&rows, &[], 0.102) - 1.0).abs() < 1e-6, "{rows:?}");
        assert!((on(&rows, &[], 0.106) - 80.0).abs() < 1e-6, "{rows:?}");
    }
}

/// The train over the first 400 m of the first two of three tracks 40 m apart, and another claim
/// on the third over its last 100 m: the third takes no prior beside the train, where its own
/// claim kept the train's ends from it and its row to 900 m took a third of the prior beside the
/// train (Sol 2 of the review of 2026-12-05).
#[test]
fn a_third_track_with_a_claim_elsewhere_takes_no_prior_beside_the_train() {
    let tracks: Vec<Track> = (0..3)
        .map(|track| straight(track as i64 + 1, 40.0 * track as f64, 0.100, 0.109))
        .collect();
    let mut intervals = half_and_half([400.0; 2]);
    let end = length(&tracks[2]);
    intervals.insert((3, 0), vec![claim(3, 0, end - 100.0, end, 1.0)]);
    let rows = expand(&tracks, &[("R", "", 0); 3], &intervals);
    assert!((on(&rows, &[], 0.102) - 1.0).abs() < 1e-6, "{rows:?}");
    assert_eq!(on(&rows, &[3], 0.102), 0.0, "{rows:?}");
}

/// The train over the first 400 m of the first two of three tracks 40 m apart, both mapped in two
/// pieces meeting at 400 m: the third takes no prior beside the train, where a claim ending at its
/// piece's end cut nothing and the third track's row took a third of the prior beside the train
/// (Sol 2 of the review of 2026-12-05).
#[test]
fn a_claim_ending_where_its_pieces_meet_cuts_the_tracks_beside() {
    let split = 0.100 + 400.0 / 111_320.0;
    let tracks: Vec<Track> = vec![
        (1, vec![(0.0, 0.100), (0.0, split), (0.0, 0.109)]),
        (2, vec![(40.0, 0.100), (40.0, split), (40.0, 0.109)]),
        straight(3, 80.0, 0.100, 0.109),
    ];
    let tags = [("R", "", 0); 3];
    let (_, pieces) = super::conservation_tests::network(&tracks, &tags);
    let rows = expand(
        &tracks,
        &tags,
        &half_and_half([pieces[&(1, 0)].to_m, pieces[&(2, 0)].to_m]),
    );
    assert!((on(&rows, &[], 0.102) - 1.0).abs() < 1e-6, "{rows:?}");
    assert_eq!(on(&rows, &[3], 0.102), 0.0, "{rows:?}");
}

/// Thirty trains a day over the whole of `way`'s two 400 m pieces.
fn timetabled(way: i64) -> HashMap<(i64, i16), Vec<Interval>> {
    let thirty = |segment: i16| {
        let mut claim = claim(way, segment, 0.0, 400.0, 1.0);
        claim.passenger = 30.0;
        claim
    };
    HashMap::from([((way, 0), vec![thirty(0)]), ((way, 1), vec![thirty(1)])])
}

/// A timetabled main track and a 200 m branch of the same line leaving one of its nodes at 25
/// degrees: the branch takes no prior within the line's 50 m gate of the main, its first 118 m,
/// and the line's 80 beyond, where the whole branch took none (Grok 2, Sol 4 of the review of
/// 2026-12-05).
#[test]
fn a_steep_branch_keeps_its_prior_beyond_the_gate() {
    let east = |metres: f64| 0.100 + metres / 111_320.0;
    let angle = 25f64.to_radians();
    let along = |metres: f64| (metres * angle.sin(), east(400.0 + metres * angle.cos()));
    let tracks = [
        (
            1,
            vec![(0.0, east(0.0)), (0.0, east(400.0)), (0.0, east(800.0))],
        ),
        (2, vec![along(0.0), along(200.0)]),
    ];
    let rows = expand(&tracks, &[("R", "", 0); 2], &timetabled(1));
    assert_eq!(on(&rows, &[2], along(60.0).1), 0.0, "{rows:?}");
    assert!(
        (on(&rows, &[2], along(170.0).1) - 80.0).abs() < 1e-6,
        "{rows:?}"
    );
}

/// A timetabled main track and a track of the same line crossing it at 60 degrees with no node
/// between them, as on a bridge: the crossing track keeps the line's prior of 80, where it was
/// taken for a turnout and left none (Sol 4 of the review of 2026-12-05).
#[test]
fn a_track_crossing_the_line_without_a_junction_keeps_its_prior() {
    let east = |metres: f64| 0.100 + metres / 111_320.0;
    let run = 100.0 / 60f64.to_radians().tan();
    let tracks = [
        (
            1,
            vec![(0.0, east(0.0)), (0.0, east(400.0)), (0.0, east(800.0))],
        ),
        (
            2,
            vec![(-100.0, east(300.0 - run)), (100.0, east(300.0 + run))],
        ),
    ];
    let rows = expand(&tracks, &[("R", "", 0); 2], &timetabled(1));
    assert!(
        (on(&rows, &[2], east(300.0)) - 80.0).abs() < 1e-6,
        "{rows:?}"
    );
}

/// Four tracks of one line 40 m apart, the outer two beginning 300 m and 300.2 m in: the rows are
/// the same in either order of the input, where the cut a row first made at either beginning was
/// kept and the other, within the 0.5 m tolerance, dropped (Sol 10 of the review of 2026-12-05).
#[test]
fn cuts_within_the_tolerance_are_kept_whatever_the_row_order() {
    let east = |metres: f64| 0.100 + metres / 111_320.0;
    let tracks: Vec<Track> = [(-40.0, 300.0), (0.0, 0.0), (40.0, 0.0), (80.0, 300.2)]
        .into_iter()
        .enumerate()
        .map(|(track, (offset, west))| straight(track as i64 + 1, offset, east(west), east(1000.0)))
        .collect();
    let sorted = |rows: Vec<Row>| {
        let mut rows: Vec<(i64, i64, i64)> = rows
            .into_iter()
            .map(|(way, west, east, _)| {
                (
                    way,
                    (west * 1e9).round() as i64,
                    (east * 1e9).round() as i64,
                )
            })
            .collect();
        rows.sort_unstable();
        rows
    };
    let tags = [("R", "", 0); 4];
    let reversed: Vec<Track> = tracks.iter().rev().cloned().collect();
    assert_eq!(
        sorted(expand(&tracks, &tags, &HashMap::new())),
        sorted(expand(&reversed, &tags, &HashMap::new()))
    );
}

/// A track of a line bent 2.4 degrees at a vertex and its twin 4.9 m off, 85.8 m long, whose
/// middle falls where its feet reach neither of the track's two segments, a stretch of 0.14 m too
/// short for the partition to cut: the twin carries half the line's prior of 80 like the track
/// beside it, where it read the whole of it alone (Sol 3 of the review of 2026-12-05; EFVM's
/// double track at 40.48 W, 19.54 S).
#[test]
fn a_twin_whose_middle_faces_a_bend_shares_its_prior() {
    let east = |metres: f64| 0.100 + metres / 111_320.0;
    let tracks = [
        (
            1,
            vec![
                (0.0, east(0.0)),
                (4.838, east(43.13)),
                (10.9, east(129.818)),
            ],
        ),
        (2, vec![(4.9, east(0.0)), (11.632, east(85.536))]),
    ];
    let rows = expand(&tracks, &[("R", "", 0); 2], &HashMap::new());
    assert!(
        (on(&rows, &[2], east(42.0)) - 40.0).abs() < 1e-6,
        "{rows:?}"
    );
    assert!((on(&rows, &[], east(42.0)) - 80.0).abs() < 1e-6, "{rows:?}");
}

/// A track of ref A carrying a train, shared with the track without tags 10 m beside it, and a
/// track of ref B 128 m off with no timetable, ten tracks without tags between them every 10 to 13
/// m: B keeps its line's prior, once over the tracks that count with it, where the closure through
/// the tracks without tags joined both lines in one section and B took the zero A's train gave
/// it (Sol 2 of the sixth reading).
#[test]
fn a_closure_through_untagged_tracks_keeps_two_lines_apart() {
    let offsets = [
        0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 63.0, 76.0, 89.0, 102.0, 115.0, 128.0,
    ];
    let tracks: Vec<Track> = offsets
        .iter()
        .enumerate()
        .map(|(track, &offset)| straight(track as i64 + 1, offset, 0.100, 0.109))
        .collect();
    let mut tags = vec![("", "", 0); offsets.len()];
    tags[0] = ("A", "", 0);
    tags[offsets.len() - 1] = ("B", "", 0);
    let end = length(&tracks[0]);
    let intervals = HashMap::from([
        ((1, 0), vec![claim(1, 0, 0.0, end, 0.5)]),
        ((2, 0), vec![claim(2, 0, 0.0, end, 0.5)]),
    ]);
    let rows = expand(&tracks, &tags, &intervals);
    assert!(on(&rows, &[12], 0.104) > 0.0, "{rows:?}");
    assert!((on(&rows, &[], 0.104) - 81.0).abs() < 1e-6, "{rows:?}");
}

/// Twenty freight trains a day over the whole of `way`'s piece `segment`, `to_m` long.
fn freight_over(way: i64, segment: i16, to_m: f64) -> Interval {
    let mut freight = claim(way, segment, 0.0, to_m, 1.0);
    freight.passenger = 0.0;
    freight.passenger_status = 0;
    freight.freight = 20.0;
    freight.freight_status = 1;
    freight
}

/// Three tracks of a line 40 m apart, the first two mapped in two pieces meeting at 400 m: the
/// passenger train over their first pieces and freight over both: the third takes no passenger
/// prior beside the passenger train, where the freight running on past the pieces' meeting hid the
/// passenger train's end and the third track's row took a third of the prior beside it, 146.7 of
/// 120 (Sol 1 of the sixth reading).
#[test]
fn a_passenger_end_where_freight_runs_on_cuts_the_tracks_beside() {
    let split = 0.100 + 400.0 / 111_320.0;
    let tracks: Vec<Track> = vec![
        (1, vec![(0.0, 0.100), (0.0, split), (0.0, 0.109)]),
        (2, vec![(40.0, 0.100), (40.0, split), (40.0, 0.109)]),
        straight(3, 80.0, 0.100, 0.109),
    ];
    let tags = [("R", "", 0); 3];
    let (_, pieces) = super::conservation_tests::network(&tracks, &tags);
    let mut intervals = half_and_half([pieces[&(1, 0)].to_m, pieces[&(2, 0)].to_m]);
    for way in [1, 2] {
        for segment in [0, 1] {
            let to_m = pieces[&(way, segment)].to_m;
            intervals
                .entry((way, segment))
                .or_default()
                .push(freight_over(way, segment, to_m));
        }
    }
    let rows = expand(&tracks, &tags, &intervals);
    assert!((on(&rows, &[], 0.102) - 1.0).abs() < 1e-6, "{rows:?}");
    assert_eq!(on(&rows, &[3], 0.102), 0.0, "{rows:?}");
}

/// Three tracks of one line 10 m apart without a timetable: one with the ref, one with the name,
/// and between them one with both, the name-only track first in the square: the line carries its
/// prior of 80 once, where a track with only the ref and one with only the name, which are never
/// compared, split the line by the order of its segments and one of them took the whole prior
/// beside the other two's halves, 160 (the reading of round 7).
#[test]
fn a_line_tagged_three_ways_is_one_line_whatever_the_order() {
    let tracks = [
        straight(1, 10.0, 0.100, 0.109),
        straight(2, -10.0, 0.100, 0.109),
        straight(3, 0.0, 0.100, 0.109),
    ];
    let tags = [("", "N", 0), ("R", "", 0), ("R", "N", 0)];
    let rows = expand(&tracks, &tags, &HashMap::new());
    assert!((on(&rows, &[], 0.104) - 80.0).abs() < 1e-6, "{rows:?}");
}

/// Two lines of refs R1 and R2 both named N, 20 m apart without a timetable, and a track named N
/// without a ref between them, first in the square: each line carries its own prior, 160 over the
/// three, where the name both refs carry joined them as one line, 80 (the reading of round 7).
#[test]
fn two_refs_sharing_a_name_stay_two_lines() {
    let tracks = [
        straight(1, 0.0, 0.100, 0.109),
        straight(2, 10.0, 0.100, 0.109),
        straight(3, -10.0, 0.100, 0.109),
    ];
    let tags = [("", "N", 0), ("R1", "N", 0), ("R2", "N", 0)];
    let rows = expand(&tracks, &tags, &HashMap::new());
    assert!((on(&rows, &[], 0.104) - 160.0).abs() < 1e-6, "{rows:?}");
    assert!((on(&rows, &[3], 0.104) - 80.0).abs() < 1e-6, "{rows:?}");
}

/// Lines A and B 20 m apart without a timetable, A mapped in two ways meeting 400 m into the 1 km
/// stretch, and a track without tags between them, the rows in the order A west, B, A east, the
/// middle track: each line carries its prior once at every point, in that order as in the order
/// of the ways, where the cuts gave the middle track to A and its row counted with B, 120 of 160
/// west of the meeting (Sol 1 of the final reading of round 7); the rows leave in the order they
/// came.
#[test]
fn a_track_between_two_lines_counts_alike_whatever_the_row_order() {
    let meeting = 0.100 + 400.0 / 111_320.0;
    let tracks = [
        (1, vec![(0.0, 0.100), (0.0, meeting)]),
        straight(4, 20.0, 0.100, 0.109),
        (2, vec![(0.0, meeting), (0.0, 0.109)]),
        straight(3, 10.0, 0.100, 0.109),
    ];
    let tags = [("A", "", 0), ("B", "", 0), ("A", "", 0), ("", "", 0)];
    let sorted = |rows: Vec<Row>| {
        let mut rows: Vec<(i64, i64, i64, i64)> = rows
            .into_iter()
            .map(|(way, west, east, trains)| {
                let round = |value: f64| (value * 1e6).round() as i64;
                (way, round(west), round(east), round(trains))
            })
            .collect();
        rows.sort_unstable();
        rows
    };
    let rows = expand(&tracks, &tags, &HashMap::new());
    let mut ways: Vec<i64> = rows.iter().map(|row| row.0).collect();
    ways.dedup();
    assert_eq!(ways, [1, 4, 2, 3], "the rows leave in the order they came");
    let by_way = [0, 2, 3, 1];
    assert_eq!(
        sorted(rows.clone()),
        sorted(expand(
            &by_way.map(|at| tracks[at].clone()),
            &by_way.map(|at| tags[at]),
            &HashMap::new()
        ))
    );
    for longitude in [0.102, 0.106] {
        assert!((on(&rows, &[], longitude) - 160.0).abs() < 1e-6, "{rows:?}");
    }
}

/// Line A 10 m beside a track without tags, a second such track and line B each 10 m beyond, A
/// turning away by a degree 600 m in and leaving the first track's gate at 887 m, without a
/// timetable: each line carries its prior once at every point, where the cut at which the first
/// track leaves A for B reached A's tracks only, the first track's own look at the point came
/// within the cut's tolerance and was skipped, and the second track's and B's rows counted their
/// middles' set beyond it, 186.7 of 160 (the final reading of round 7).
#[test]
fn a_track_leaving_one_line_for_another_cuts_both_lines() {
    let bend = 0.100 + 600.0 / 111_320.0;
    let away = 20.0 + 400.0 * 1f64.to_radians().tan();
    let tracks = [
        (1, vec![(20.0, 0.100), (20.0, bend), (away, 0.109)]),
        straight(2, -10.0, 0.100, 0.109),
        straight(3, 10.0, 0.100, 0.109),
        straight(4, 0.0, 0.100, 0.109),
    ];
    let tags = [("A", "", 0), ("B", "", 0), ("", "", 0), ("", "", 0)];
    let rows = expand(&tracks, &tags, &HashMap::new());
    for longitude in [0.1045, 0.1085] {
        assert!((on(&rows, &[], longitude) - 160.0).abs() < 1e-6, "{rows:?}");
    }
}

/// A whole-line count of 120 trains a day on the western piece of line R's track and 20 on its
/// eastern, the pieces meeting 400 m into the stretch, and the track's twin 10 m off with no claim:
/// the line carries 120 west of the meeting and 20 east of it, where passengers claimed on both
/// sides cut nothing and the twin's row counted the east's share on both sides, 70 of 120 west
/// (Sol 4 of the final reading of round 7).
#[test]
fn a_whole_line_count_changing_where_two_pieces_meet_cuts_the_twin() {
    let meeting = 0.100 + 400.0 / 111_320.0;
    let tracks: Vec<Track> = vec![
        (1, vec![(0.0, 0.100), (0.0, meeting), (0.0, 0.109)]),
        straight(2, 10.0, 0.100, 0.109),
    ];
    let tags = [("R", "", 0); 2];
    let (_, pieces) = super::conservation_tests::network(&tracks, &tags);
    let whole_line = |segment: i16, trains: f64| {
        let piece = &pieces[&(1, segment)];
        let mut count = claim(1, segment, piece.from_m, piece.to_m, 1.0);
        count.source_id = 3;
        count.passenger = trains;
        count.matching = 2;
        count
    };
    let intervals = HashMap::from([
        ((1, 0), vec![whole_line(0, 120.0)]),
        ((1, 1), vec![whole_line(1, 20.0)]),
    ]);
    let rows = expand(&tracks, &tags, &intervals);
    assert!((on(&rows, &[], 0.102) - 120.0).abs() < 1e-6, "{rows:?}");
    assert!((on(&rows, &[], 0.106) - 20.0).abs() < 1e-6, "{rows:?}");
}

/// A line's two tracks 20 m apart carrying its whole-line count of 120 trains a day, from a source
/// of rank 1, and a track without tags between them carrying 20 trains of a timetable of rank 5 as
/// its own share: the line keeps its 120 over its two tracks beside the 20, where the higher rank
/// won the section and left the line's tracks at no train, 20 of 140 (Mumbai's Central Line; the
/// final reading of round 7).
#[test]
fn a_higher_ranked_track_leaves_the_line_its_own_count() {
    let tracks = [
        straight(1, 10.0, 0.100, 0.109),
        straight(2, -10.0, 0.100, 0.109),
        straight(3, 0.0, 0.100, 0.109),
    ];
    let tags = [("", "N", 0), ("", "N", 0), ("", "", 0)];
    let end = length(&tracks[0]);
    let count = |way: i64, source: u16, trains: f64, own_share: bool| {
        let mut count = claim(way, 0, 0.0, end, 1.0);
        count.source_id = source;
        count.passenger = trains;
        if !own_share {
            count.matching = 2;
        }
        count
    };
    let intervals = HashMap::from([
        ((1, 0), vec![count(1, 3, 120.0, false)]),
        ((2, 0), vec![count(2, 3, 120.0, false)]),
        ((3, 0), vec![count(3, 4, 20.0, true)]),
    ]);
    let rows = expand(&tracks, &tags, &intervals);
    assert!((on(&rows, &[1, 2], 0.104) - 120.0).abs() < 1e-6, "{rows:?}");
    assert!((on(&rows, &[], 0.104) - 140.0).abs() < 1e-6, "{rows:?}");
}
