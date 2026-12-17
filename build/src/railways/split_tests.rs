//! Tests for `split`.

use super::*;
use crate::railways::{
    merge::{CategoryFlow, STATUS_ESTIMATED, STATUS_KNOWN, STATUS_UNKNOWN},
    model::RailModel,
};

fn flow(daily: f64, source_id: u16, status: u8) -> CategoryFlow {
    CategoryFlow {
        periods: [daily * 0.7, daily * 0.2, daily * 0.1],
        missing_calendar_estimate: [0.0; 3],
        status,
        source_id,
        matching: 2,
        stop: 0,
    }
}

fn resolved_iv(from_m: f64, to_m: f64, pax: f64, pax_src: u16, frt: f64) -> Interval {
    Interval {
        missing_calendar_estimate: [0.0; 2],
        osm_id: 762074149,
        segment_idx: 0,
        from_m,
        to_m,
        country: *b"US",
        source_id: 111,
        passenger: 0.0,
        freight: 0.0,
        passenger_status: STATUS_UNKNOWN,
        freight_status: STATUS_UNKNOWN,
        matching: 2,
        stop: 0,
        resolved_section: Some(Box::new(RowTraffic {
            passenger: flow(pax, pax_src, STATUS_ESTIMATED),
            freight: flow(frt, 111, STATUS_ESTIMATED),
        })),
    }
}

/// An interval ending a hair past a cut, closer than the cut tolerance, counts on the piece it
/// covers and not on the one beyond: a resolved section, and a timetable's count, where two
/// shares of one passage meeting a hair apart put both on the next piece (review of 2026-12-04).
#[test]
fn an_interval_overhanging_a_cut_by_less_than_the_tolerance_counts_on_one_piece() {
    let model = RailModel::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../years/tables/2024/rail-model.json")
            .as_path(),
    )
    .unwrap();
    let piece = Piece::new(
        0.0,
        0.0,
        169.29,
        vec![[-71.2610, 42.0941], [-71.2617, 42.0956]],
    );
    let parent = ParentRow {
        osm_id: 762074149,
        segment_idx: 0,
        original: ChildGeom {
            start_gx: 0,
            start_gy: 0,
            end_gx: 100,
            end_gy: 100,
            length_m: 169.29,
        },
        rail_type: 0,
        country: *b"US",
    };
    let timetable = Interval {
        missing_calendar_estimate: [0.0; 2],
        osm_id: 762074149,
        segment_idx: 0,
        from_m: 114.2,
        to_m: 169.29,
        country: *b"US",
        source_id: 2079,
        passenger: 13.37,
        freight: 0.0,
        passenger_status: STATUS_KNOWN,
        freight_status: STATUS_UNKNOWN,
        matching: 2,
        stop: 0,
        resolved_section: None,
    };
    // First resolved interval overhangs 114.2 by 1e-5 m (< CUT_EPS_M), so split deduplicates
    // the cut to 114.2; child [114.2, 169.29] must take the second resolved interval, not the first.
    let both = split_parent(
        &model,
        ParentRow { ..parent },
        Some(&piece),
        &[
            resolved_iv(0.0, 114.20001, 0.0, 111, 5.0),
            resolved_iv(114.20001, 169.29, 13.37, 2079, 0.0),
            timetable.clone(),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(both.len(), 2);
    let first = both[0].resolved_section.unwrap();
    let second = both[1].resolved_section.unwrap();
    assert_eq!(first.passenger.source_id, 111);
    assert_eq!(second.passenger.source_id, 2079);
    assert!((second.passenger.periods.iter().sum::<f64>() - 13.37).abs() < 1e-6);

    // When the second child has no resolved section, a 1e-5 m overhang must not leak onto it.
    let one = split_parent(
        &model,
        ParentRow { ..parent },
        Some(&piece),
        &[
            resolved_iv(0.0, 114.20001, 0.0, 111, 5.0),
            timetable.clone(),
        ],
        &[],
    )
    .unwrap();
    assert_eq!(one.len(), 2);
    assert!(one[0].resolved_section.is_some());
    assert!(one[1].resolved_section.is_none());

    // Two shares of one timetable meeting a hair apart: each piece carries one.
    let shares = split_parent(
        &model,
        parent,
        Some(&piece),
        &[
            Interval {
                from_m: 0.0,
                to_m: 114.20001,
                ..timetable.clone()
            },
            timetable,
        ],
        &[],
    )
    .unwrap();
    assert_eq!(shares.len(), 2);
    for child in &shares {
        let trains: f64 = child.traffic.passenger.periods.iter().sum();
        assert!((trains - 13.37).abs() < 1e-6, "{trains} trains");
    }
}
