//! Tests for `spatial`.

use super::*;
use serde_json::json;

#[test]
fn spatial_rail_dates_respect_field_precedence_quarters_closures_and_empty_cutoffs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lines.geojson");
    let geom = json!({"type": "LineString", "coordinates": [[116.3, 39.9], [116.4, 39.9]]});
    let feature = |props: Value| json!({"type": "Feature", "properties": props, "geometry": geom});
    // SegmentOpenDate 2021-12-26 beats later OpenDate 2025-12-26; 2024Q4 kept; 2025-02-12 dropped;
    // CloseDate 2024-10-28 dropped; CloseDate 2025-12-20 kept; corrupt OpenSeason ignored when earlier field parses.
    let epoch_2021_12_26 = NaiveDate::from_ymd_opt(2021, 12, 26)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis();
    let collection = json!({"type": "FeatureCollection", "features": [
        feature(json!({"Status": "ok", "SegmentOpenDate": epoch_2021_12_26, "OpenDate": "2025-12-26", "OpenSeason": "d/9BmH"})),
        feature(json!({"Status": "ok", "OpenSeason": "2024Q4"})),
        feature(json!({"Status": "ok", "OpenDate": "2025-02-12", "OpenSeason": "2025Q1"})),
        feature(json!({"Status": "ok", "OpenDate": "2010-01-01", "CloseDate": "2024-10-28"})),
        feature(json!({"Status": "ok", "OpenDate": "2010-01-01", "CloseDate": "2025-12-20"})),
    ]});
    std::fs::write(&path, serde_json::to_vec(&collection).unwrap()).unwrap();
    let object = RailObject::Geojson {
        input: "cn-metro".into(),
        source_id: 2079,
        country: "CN".into(),
        category: "metro".into(),
        rail_types: vec![2],
        radius_m: 120.0,
        fields: BTreeMap::new(),
        accepted: BTreeMap::from([("Status".into(), vec!["ok".into()])]),
        excluded: BTreeMap::new(),
        start_fields: vec![
            "SegmentOpenDate".into(),
            "OpenDate".into(),
            "OpenSeason".into(),
        ],
        end_fields: vec!["CloseDate".into()],
    };
    let rows = convert(&path, &object, NaiveDate::from_ymd_opt(2025, 1, 1).unwrap()).unwrap();
    let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["cn-metro/0/0", "cn-metro/1/0", "cn-metro/4/0"]);

    // Date filtering that removes every accepted line succeeds with an empty result.
    let empty = convert(&path, &object, NaiveDate::from_ymd_opt(1990, 1, 1).unwrap()).unwrap();
    assert!(empty.is_empty());

    // A feed containing only points or degenerate one-point lines still fails as unusable.
    let broken_path = dir.path().join("broken.geojson");
    let broken = json!({"type": "FeatureCollection", "features": [
        {"type": "Feature", "properties": {"Status": "ok", "OpenDate": "2020-01-01"},
         "geometry": {"type": "Point", "coordinates": [116.3, 39.9]}},
        {"type": "Feature", "properties": {"Status": "ok", "OpenDate": "2020-01-01"},
         "geometry": {"type": "LineString", "coordinates": [[116.3, 39.9]]}},
    ]});
    std::fs::write(&broken_path, serde_json::to_vec(&broken).unwrap()).unwrap();
    assert!(
        convert(
            &broken_path,
            &object,
            NaiveDate::from_ymd_opt(2025, 1, 1).unwrap()
        )
        .is_err()
    );
}
