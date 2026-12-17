//! Streamed shares preserve the precision needed by the click list's cutoff.

use super::rows::shot_bands_db;
use super::*;
use crate::percentiles::tests::contributor;
use crate::rows::Row;
use crate::update::{LayerAnswer, Statistics};
use tiles::geo::{LocalFrame, Mercator};

#[test]
fn streamed_loudness_shares_do_not_cross_the_list_cutoff_by_rounding() {
    let below_cutoff = 0.0099;
    let mut first_part = contributor(1, Layer::Road, 40.0, 10.0);
    first_part.share = Some(0.004876);
    let mut second_part = contributor(2, Layer::Road, 40.0, 10.0);
    second_part.share = Some(below_cutoff - first_part.share.unwrap());
    let read_display = |_, _| Ok(json!({"name": "Fixture road"}));
    let update = Update {
        partial: false,
        percentiles: None,
        loudness: None,
        rest_share: Some(below_cutoff),
        aircraft_kinds: None,
        aircraft_events: None,
        lat: 0.0,
        lon: 0.0,
        frame: LocalFrame::at(Mercator::from_degrees(0.0, 0.0)),
        receiver_altitude_m: 4.0,
        reflection_db: 0.0,
        weather: None,
        building: None,
        facade_exposure: None,
        surroundings: None,
        layers: vec![LayerAnswer {
            layer: Layer::Aircraft,
            energy: [0.0; PERIODS],
            omitted_bound: [0.0; PERIODS],
            evaluated: 0,
            candidates: 0,
            nden_sone: None,
            share: Some(below_cutoff),
            unlisted: None,
            unlisted_sources: 0,
        }],
        rows: vec![Row {
            parts: vec![first_part, second_part],
            nden_sone: None,
            share: Some(below_cutoff),
        }],
        flights: Vec::new(),
        pieces: Vec::new(),
        arrival: None,
        statistics: Statistics {
            rings_read: 1,
            reads: 0,
            bytes: 0,
            read_seconds: 0.0,
            candidate_seconds: 0.0,
            evaluate_seconds: 0.0,
            elapsed_seconds: 0.0,
        },
        display_record: &read_display,
    };
    let answer: Value = serde_json::from_str(&update_line(&update, 1).unwrap()).unwrap();
    let row = &answer["top_contributors"][0];
    for share in [
        &row["share"],
        &answer["sources"][0]["share"],
        &answer["rest_share"],
    ] {
        assert_eq!(share.as_f64().unwrap(), below_cutoff);
        assert!(share.as_f64().unwrap() < 0.01);
    }
    assert_eq!(
        row["parts"][0]["share"].as_f64().unwrap(),
        0.004876 / below_cutoff
    );
}

/// A range's single shot per band is the energy it delivers in a day over its shots a day: 100
/// shots delivering 40 dB(A) in a band through the day's 12 hours are 40 + 10 lg(43,200 / 100) =
/// 66.4 dB(A) each, unweighted 26.2 dB more at 63 Hz. A band nothing arrives in is null; a source
/// that is no range, or a range without shots, has no shot.
#[test]
fn a_ranges_single_shot_is_its_days_energy_over_its_shots() {
    let mut range = contributor(1, Layer::Industry, 40.0, 100.0);
    range.band_hours[0] = 1e4 * 12.0;
    range.band_hours[4] = 1e4 * 12.0;
    let display = |shots: f64| json!({"weapons": "rifle", "events_per_day": [shots, 10.0, 0.0]});
    let bands = shot_bands_db(&display(90.0), &range).unwrap();
    assert_eq!(
        (&bands[0], &bands[4], &bands[7]),
        (&json!(92.6), &json!(66.4), &Value::Null)
    );
    assert!(shot_bands_db(&json!({"events_per_day": [90.0, 10.0, 0.0]}), &range).is_none());
    assert!(shot_bands_db(&display(-10.0), &range).is_none());
    range.band_hours = [0.0; physics::bands::BANDS];
    assert!(shot_bands_db(&display(90.0), &range).is_none());
}
