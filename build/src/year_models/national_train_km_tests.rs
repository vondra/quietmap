//! Tests for `national_train_km`.

use super::*;
use serde_json::json;

/// A figure's error is the median of its last four changes neither end of which falls in
/// 2020-2022, times one plus its age before the map's year: a 2024 figure on the 2026 map
/// errs three times its changes' median; fewer than four such changes give none.
#[test]
fn the_error_reads_changes_outside_the_pandemic_and_grows_with_the_figures_age() {
    let series: BTreeMap<i32, f64> = [
        (2015, 100.0),
        (2016, 101.0),
        (2017, 103.02),
        (2018, 106.1106),
        (2019, 107.171706),
        (2020, 80.0),
        (2021, 90.0),
        (2022, 95.0),
        (2023, 110.0),
        (2024, 112.2),
    ]
    .into_iter()
    .collect();
    let error = passenger_error(&series, 2024, 2026).unwrap();
    // 2024 +2 %, 2019 +1 %, 2018 +3 %, 2017 +2 %: 2023's change from 2022 does not count.
    assert_eq!((error.year, error.age), (2024, 2));
    assert!((error.error - 3.0 * 0.02).abs() < 1e-9, "{error:?}");
    assert!(passenger_error(&series, 2018, 2024).is_none());
}

/// The latest year within the interval, a day of it; Eurostat's EL and UK, no aggregates.
#[test]
fn national_train_km_reads_eurostat_json_stat() {
    let index = |codes: &[&str]| {
        serde_json::Value::Object(
            codes
                .iter()
                .enumerate()
                .map(|(i, code)| (code.to_string(), json!(i)))
                .collect(),
        )
    };
    let (trains, geos, years) = (
        ["TOTAL", "TRN_GD", "TRN_PAS"],
        ["CZ", "EL", "EU27_2020", "UK"],
        ["2019", "2023", "2024", "2025"],
    );
    let mut values = serde_json::Map::new();
    let mut put = |train: usize, geo: usize, year: usize, value: f64| {
        values.insert(((train * 4 + geo) * 4 + year).to_string(), json!(value));
    };
    put(2, 0, 2, 141_622.0);
    put(2, 0, 3, 142_002.0);
    put(1, 0, 1, 29_898.0);
    put(2, 1, 0, 9_531.0);
    put(2, 1, 1, 6_090.0);
    put(1, 2, 2, 1.0);
    put(1, 3, 0, 33_941.0);
    put(0, 3, 0, 594_460.0);
    let dataset = json!({
        "id": ["freq", "unit", "train", "geo", "time"],
        "size": [1, 1, 3, 4, 4],
        "dimension": {
            "freq": {"category": {"index": index(&["A"])}},
            "unit": {"category": {"index": index(&["THS_TRKM"])}},
            "train": {"category": {"index": index(&trains)}},
            "geo": {"category": {"index": index(&geos)}},
            "time": {"category": {"index": index(&years)}},
        },
        "value": values,
    });
    let national = from_eurostat(&dataset, 2019..=2024, 2024).unwrap();
    assert_eq!(national.len(), 3);
    assert_eq!(
        national[b"CZ"].passenger,
        Some((2024, 141_622_000.0 / 366.0))
    );
    assert_eq!(national[b"CZ"].freight, Some((2023, 29_898_000.0 / 365.0)));
    assert_eq!(national[b"GR"].passenger, Some((2023, 6_090_000.0 / 365.0)));
    assert_eq!(national[b"GR"].freight, None);
    assert_eq!(national[b"GB"].freight, Some((2019, 33_941_000.0 / 365.0)));
    assert_eq!(national[b"GB"].passenger, None);
    assert!(from_eurostat(&dataset, 2004..=2024, 2024).is_err());
}
