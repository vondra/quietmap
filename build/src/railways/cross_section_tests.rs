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
