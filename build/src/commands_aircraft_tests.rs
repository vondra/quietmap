//! Tests for `commands_aircraft`.

#[test]
fn a_missing_provider_receipt_cannot_complete_an_aircraft_stage() {
    let root = tempfile::tempdir().unwrap();
    let window = crate::boxes::Window {
        baseline_days: vec!["2000-01-01".into()],
        increment_days: vec!["2000-01-01".into()],
    };
    assert!(super::require_days(root.path(), &window).is_err());
    for kind in ["segments", "flights"] {
        std::fs::create_dir(root.path().join(kind)).unwrap();
        std::fs::write(
            root.path().join(kind).join("2000-01-01.arrow"),
            b"written day",
        )
        .unwrap();
    }
    let mut admission = serde_json::json!({
        "baseline_days":["2000-01-01"], "increment_days":[],
        "primary":{}, "secondary":{}
    });
    let path = root.path().join("admission.json");
    std::fs::write(&path, serde_json::to_vec(&admission).unwrap()).unwrap();
    assert!(super::require_days(root.path(), &window).is_err());
    admission["increment_days"] = serde_json::json!(["2000-01-01"]);
    admission["baseline_days"] = serde_json::json!([]);
    std::fs::write(&path, serde_json::to_vec(&admission).unwrap()).unwrap();
    assert!(super::require_days(root.path(), &window).is_err());
    admission["baseline_days"] = serde_json::json!(["2000-01-01"]);
    std::fs::write(&path, serde_json::to_vec(&admission).unwrap()).unwrap();
    super::require_days(root.path(), &window).unwrap();
}
