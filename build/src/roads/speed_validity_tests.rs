//! Tests for `speed_validity`.

use super::*;
#[test]
fn a_future_law_never_changes_the_historical_cap() {
    let history = |from: &str, until: Option<&str>, speed: f64| Record {
        country: "JP".into(),
        value: json!(speed),
        valid_from: from.into(),
        valid_until: until.map(str::to_owned),
        source_url: "https://example.org/law".into(),
        scope: "fixture".into(),
    };
    let rows = vec![
        history("2000-01-01", Some("2001-04-01"), 80.0),
        history("2001-04-01", None, 90.0),
    ];
    assert_eq!(
        selected(rows, "2000-12-31".parse().unwrap(), Kind::HeavySpeeds).unwrap()["rows"][0]["value"],
        80.0
    );
    let rows = vec![history("2001-04-01", None, 90.0)];
    assert_eq!(
        selected(rows, "2001-04-01".parse().unwrap(), Kind::HeavySpeeds).unwrap()["rows"][0]["value"],
        90.0
    );
}

#[test]
fn committed_2024_heavy_speeds_match_dated_history_and_2026_where_still_valid() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../years/tables");
    let history_bytes = std::fs::read(root.join("2024/road-heavy-history.json")).unwrap();
    let history: History = serde_json::from_slice(&history_bytes).unwrap();
    for row in &history.rows {
        assert!(
            row.scope.contains(
                "Model proxy: applied as a country-wide cap for medium and heavy vehicles."
            ),
            "{} scope must state model-proxy usage",
            row.country
        );
    }
    let manifest_2024: Value =
        serde_json::from_slice(&std::fs::read(root.join("../2024.json")).unwrap()).unwrap();
    let history_input = manifest_2024["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|input| input["id"] == "practice-history-heavy-speeds")
        .unwrap();
    assert_eq!(
        history_input["url"].as_str(),
        Some(
            "https://github.com/vondra/quietmap/blob/years/years/tables/2024/road-heavy-history.json"
        ),
        "manifest must cite the years branch country history"
    );
    let scope_of = |country: &str| {
        history
            .rows
            .iter()
            .find(|row| row.country == country)
            .unwrap()
            .scope
            .as_str()
    };
    let gb_scope = scope_of("GB");
    assert!(
        gb_scope.contains("over 3,500 kg and not exceeding 12,000 kg")
            && gb_scope.contains("first used on or after 1 January 2005")
            && gb_scope.contains("attainable speed exceeding 90 km/h"),
        "GB scope must state full Reg. 36B(1A) conditions: {gb_scope}"
    );
    let au_scope = scope_of("AU");
    assert!(
        au_scope.contains("1 January 1991 for NC over 300 hp and ME over 14.5 t GVM")
            && au_scope.contains("1 July 1991"),
        "AU scope must assign the January and July 1991 cut-offs: {au_scope}"
    );
    let derived_2024 = selected(
        history.rows,
        "2024-12-31".parse().unwrap(),
        Kind::HeavySpeeds,
    )
    .unwrap();
    let committed_2024: Value =
        serde_json::from_slice(&std::fs::read(root.join("2024/heavy-speeds.json")).unwrap())
            .unwrap();
    assert_eq!(derived_2024, committed_2024);

    let history_2026: History = serde_json::from_slice(&history_bytes).unwrap();
    let derived_2026 = selected(
        history_2026.rows,
        "2026-12-31".parse().unwrap(),
        Kind::HeavySpeeds,
    )
    .unwrap();
    let committed_2026: Value =
        serde_json::from_slice(&std::fs::read(root.join("2026/heavy-speeds.json")).unwrap())
            .unwrap();
    let by_country = |table: &Value| -> BTreeMap<String, f64> {
        table["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["country"].as_str().unwrap().to_string(),
                    row["value"].as_f64().unwrap(),
                )
            })
            .collect()
    };
    let table_2026 = by_country(&committed_2026);
    for (country, value) in by_country(&derived_2026) {
        assert_eq!(
            table_2026.get(&country).copied(),
            Some(value),
            "{country} valid in 2026 must match 2026/heavy-speeds.json"
        );
    }
}
