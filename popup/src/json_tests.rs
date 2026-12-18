//! The update's JSON: shares precise enough for the list's cutoff, a range's single shot, one
//! rounding of every level, and a sound path whose terms add up.

use super::rows::shot_bands_db;
use super::*;
use crate::distribution::Distribution;
use crate::evaluate::Path;
use crate::percentiles::tests::contributor;
use crate::percentiles::{Percentiles, Resolution};
use crate::rows::Row;
use crate::update::{LayerAnswer, Statistics};
use tiles::geo::{LocalFrame, Mercator};

/// A layer delivering `energy`, nothing more told of it.
fn layer_answer(layer: Layer, energy: [f64; PERIODS]) -> LayerAnswer {
    LayerAnswer {
        layer,
        energy,
        omitted_bound: [0.0; PERIODS],
        evaluated: 0,
        candidates: 0,
        nden_sone: None,
        share: None,
        unlisted: None,
        unlisted_sources: 0,
    }
}

/// A final outdoor update of `layers`, for a test to add what it reads.
fn final_update(layers: Vec<LayerAnswer>) -> Update<'static> {
    Update {
        partial: false,
        percentiles: None,
        loudness: None,
        rest_share: None,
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
        layers,
        rows: Vec::new(),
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
        display_record: &|_, _| Ok(Value::Null),
    }
}

#[test]
fn streamed_loudness_shares_do_not_cross_the_list_cutoff_by_rounding() {
    let below_cutoff = 0.0099;
    let mut first_part = contributor(1, Layer::Road, 40.0, 10.0);
    first_part.share = Some(0.004876);
    let mut second_part = contributor(2, Layer::Road, 40.0, 10.0);
    second_part.share = Some(below_cutoff - first_part.share.unwrap());
    let mut aircraft = layer_answer(Layer::Aircraft, [0.0; PERIODS]);
    aircraft.share = Some(below_cutoff);
    let update = Update {
        rest_share: Some(below_cutoff),
        rows: vec![Row {
            parts: vec![first_part, second_part],
            nden_sone: None,
            share: Some(below_cutoff),
        }],
        ..final_update(vec![aircraft])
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

/// A steady place's L50 is its level, and reads so: every level is rounded from 10 lg, as the
/// percentiles are. This energy lies a hair under 55.25 dB, where 100 lg of it rounds up to 55.3.
#[test]
fn a_steady_places_l50_reads_as_its_level() {
    let energy = 334_965.439_157_826_94;
    let steady = std::array::from_fn(|_| Distribution::steady(Resolution::CLICK.bin_db, energy));
    let update = Update {
        percentiles: Some(Percentiles::of(&steady)),
        ..final_update(vec![layer_answer(Layer::Road, [energy; PERIODS])])
    };
    let answer: Value = serde_json::from_str(&update_line(&update, 1).unwrap()).unwrap();
    assert_eq!(answer["percentiles"]["l50"]["day"], json!(55.2));
    assert_eq!(answer["total"]["ld"], answer["percentiles"]["l50"]["day"]);
}

/// A sound path's terms add up to the level it ends in, calm and downwind, as a visitor adds the
/// table's rows. In calm air 60.04 dB over distance loses 0.04 dB three times and gains the
/// façades' 1.26 dB (in every sum of the path): 61.2 dB, where the terms rounded each on its own
/// read 60.0 -0.0 -0.0 -0.0 +1.3. The façades' term stays the place's number.
#[test]
fn a_sound_paths_terms_add_up_to_its_level() {
    let facades_db = 1.26;
    let equal_periods = lden_energy(&[1.0; PERIODS]);
    let at = |lden_db: f64| [physics::bands::energy(lden_db + facades_db) / equal_periods; PERIODS];
    let path = Path {
        free: at(60.04),
        air: at(60.0),
        screened: [at(59.96), at(48.36)],
        boundary: [at(59.92), at(51.33)],
        states: [at(59.92), at(44.27)],
    };
    let account = path_account(&path, &at(55.0), facades_db);
    let tenths = |value: &Value| (10.0 * value.as_f64().unwrap()).round() as i64;
    let sum = |rows: [&Value; 3]| rows.into_iter().map(tenths).sum::<i64>();
    let shared = sum(["free_lden", "air_db", "facades_db"].map(|row| &account[row]));
    for state in 0..2 {
        let own = sum(["screening_db", "ground_db", "foliage_db"].map(|row| &account[row][state]));
        assert_eq!(
            shared + own,
            tenths(&account["lden"][state]),
            "state {state} of {account}"
        );
    }
    assert_eq!(account["lden"], json!([61.2, 45.5]));
    assert_eq!(account["facades_db"], json!(1.3));
}
