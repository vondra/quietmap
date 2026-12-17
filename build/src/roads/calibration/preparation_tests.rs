//! Tests for `preparation`.

use super::*;

/// An untagged field or forest track, which no count holds, carries half a vehicle a day in both years'
/// tables. The counted local roads' 200 had put 20 on every one, 39 dB Lden at 10 m in a quiet forest.
#[test]
fn an_uncounted_track_carries_the_same_prior_in_both_years() {
    let daily = |text: &str| {
        let model: crate::roads::model::Model = serde_json::from_str(text).unwrap();
        let mut track = crate::roads::tests::road(1);
        (track.class, track.access, track.direction) = (8, 0, 0);
        (track.source_id, track.count_origin_measured, track.basis) = (0, false, 0);
        let counts = crate::roads::allocation::allocate(&track, &[], &model).0;
        counts.iter().sum::<f64>()
    };
    let then = daily(include_str!(
        "../../../../years/tables/2024/road-preparation-model.json"
    ));
    let now = daily(include_str!(
        "../../../../years/tables/2026/road-preparation-model.json"
    ));
    assert!(
        (then - 0.5).abs() < 1e-9 && (now - 0.5).abs() < 1e-9,
        "{then} {now}"
    );
}

/// A count that gives a track's total alone fills its classes as before the track had its own total:
/// as a counted local road's, whose mix the track's prior keeps.
#[test]
fn a_counted_tracks_missing_classes_are_filled_as_a_local_roads() {
    let table: crate::roads::model::Model = serde_json::from_str(include_str!(
        "../../../../years/tables/2024/road-preparation-model.json"
    ))
    .unwrap();
    let mut count = crate::roads::tests::observation();
    count.vehicle_classes = [None; 4];
    for total in (1..=80_000).map(|quarters| f64::from(quarters) / 4.0) {
        count.total = Some(total);
        assert_eq!(
            count.daily_classes(table.world[TRACK]).unwrap(),
            count.daily_classes(table.world[5]).unwrap(),
            "{total}"
        );
    }
}

/// The 2024 template and the class totals of the 2024 table make that table again, its
/// carriageways and links the template's: an uncounted two-lane rural trunk road carries 3,918
/// vehicles a day, not the 28,500 of the United States' expressways.
#[test]
fn the_calibration_writes_the_2024_table() {
    let read = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    let calibration = read(include_str!(
        "../../../../years/tables/2024/road-calibration.json"
    ));
    let table = read(include_str!(
        "../../../../years/tables/2024/road-preparation-model.json"
    ));
    let mut template = calibration["preparation"].clone();
    template["speed_transitions"] = table["speed_transitions"].clone();
    let flows = |model: &Value| -> Vec<[f64; 4]> {
        serde_json::from_value(model["world"].clone()).unwrap()
    };
    let published = flows(&table);
    let rows = std::array::from_fn(|class| {
        let [light, medium, heavy, motorcycles] = published[class];
        let total = light + medium + heavy + motorcycles;
        [total, 100.0 * medium / total, 100.0 * heavy / total]
    });
    let weekday_factor = table["weekday_to_annual_factor"].as_f64().unwrap();
    let mut written = with_priors(template, &rows, weekday_factor).unwrap();
    for (class, (written, published)) in flows(&written).iter().zip(&published).enumerate() {
        for (written, published) in written.iter().zip(published) {
            assert!((written - published).abs() < 1e-6, "class {class}");
        }
    }
    written["world"] = table["world"].clone();
    assert_eq!(written, table);
}
