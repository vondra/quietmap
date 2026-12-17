//! Tests for `periods`.

use super::*;
use crate::roads::{observation_sample::Hourly, tests::observation};

#[test]
fn complete_days_fit_the_weekday_conversion_and_overlapping_station_intervals_fail() {
    let parameters = Parameters {
        minimum_class_samples: 1,
        minimum_hourly_days: 60,
        minimum_hourly_stations: 1,
        period_by_hour: std::array::from_fn(|h| {
            if (7..19).contains(&h) {
                0
            } else if (19..23).contains(&h) {
                1
            } else {
                2
            }
        }),
        fallback_period_shares: None,
        preparation: None,
    };
    let mut rows = Vec::new();
    for class in [0, 2, 3] {
        let mut row = observation();
        row.country = u16::from_le_bytes(*b"US");
        row.identity = class.to_string();
        row.sample.road_class = Some(class);
        row.sample.hourly = Some(Hourly {
            complete_days: 70,
            all_vehicles: [100.0; 24],
            heavy_vehicles: Some([10.0; 24]),
            weekday_days: 50,
            weekday_vehicles: 2000.0,
        });
        rows.push(row);
    }
    let directory = tempfile::tempdir().unwrap();
    let us_fb = [[[0.1, 0.2, 0.7]; 2]; 3];
    let th_fb = [[[0.632, 0.182, 0.186]; 2]; 3];
    let fallback = vec![
        json!({"country":"US","value":us_fb}),
        json!({"country":"TH","value":th_fb}),
    ];
    fit(&rows, &parameters, Some(&fallback), directory.path()).unwrap();
    let shares: Value = serde_json::from_slice(
        &std::fs::read(directory.path().join("road-period-shares.json")).unwrap(),
    )
    .unwrap();
    let rows_out = shares["rows"].as_array().unwrap();
    // World row, then TH from fallback, and US keeps the year's own fit (not fallback 0.1).
    assert_eq!(rows_out.len(), 3);
    assert_eq!(rows_out[1]["country"], "TH");
    assert_eq!(rows_out[2]["country"], "US");
    assert!((rows_out[2]["value"][0][0][0].as_f64().unwrap() - 0.5).abs() < 1e-9);
    let result: Value = serde_json::from_slice(
        &std::fs::read(directory.path().join("road-weekday-factor.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        result["factor"].as_f64().unwrap(),
        (2400.0 / 70.0) / (2000.0 / 50.0)
    );
    assert_eq!(result["stations"], 3);
    rows.push(rows[0].clone());
    assert!(
        fit(&rows, &parameters, None, directory.path())
            .unwrap_err()
            .to_string()
            .contains("overlapping")
    );
    // Non-string fallback country must fail validation instead of silently skipping.
    let bad_fallback = vec![json!({"country": 123, "value": th_fb})];
    assert!(
        fit(
            &rows[..3],
            &parameters,
            Some(&bad_fallback),
            directory.path()
        )
        .is_err()
    );
}
