//! Tests for `priors`.

use super::*;
use crate::roads::observation_sample::Sample;
use crate::roads::tests::observation;

/// The 2024 counts with a section length are the United States' HPMS alone: the class tables keep
/// the United States' row and no world row, and no world mix is written (the 2024 map put the US
/// shares, 1.1 % heavy on an urban secondary, on every uncounted main road outside the US).
#[test]
fn one_countrys_sections_make_no_world_class_model() {
    let parameters = Parameters {
        minimum_class_samples: 1,
        minimum_hourly_days: 1,
        minimum_hourly_stations: 1,
        period_by_hour: [0; 24],
        fallback_period_shares: None,
        preparation: None,
    };
    let rows: Vec<Observation> = (0..6)
        .flat_map(|class| {
            [1, 2].map(|environment| Observation {
                identity: format!("{class}/{environment}"),
                country: u16::from_le_bytes(*b"US"),
                vehicle_classes: [Some(950.0), Some(30.0), Some(11.0), None],
                total: Some(1_000.0),
                sample: Sample {
                    road_class: Some(class),
                    environment,
                    length_m: Some(100.0),
                    ..Default::default()
                },
                ..observation()
            })
        })
        .collect();
    let directory = tempfile::tempdir().unwrap();
    fit(&rows, &parameters, directory.path()).unwrap();
    for table in ["road-class-priors", "road-class-shares"] {
        let written: Value = serde_json::from_slice(
            &std::fs::read(directory.path().join(format!("{table}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(written["rows"].as_array().unwrap().len(), 1, "{table}");
        assert_eq!(written["rows"][0]["country"], "US", "{table}");
    }
    assert!(!directory.path().join("counted-class-shares.json").exists());
}
