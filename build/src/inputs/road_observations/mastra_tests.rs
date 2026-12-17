//! Tests for `mastra`.

#[test]
fn invalid_estimate_does_not_become_a_measured_zero() {
    assert_eq!(
        super::published_count(&serde_json::json!(-1)).unwrap(),
        None
    );
    assert_eq!(
        super::published_count(&serde_json::json!(0)).unwrap(),
        Some(0.0)
    );
    assert_eq!(
        super::published_count(&serde_json::json!(120)).unwrap(),
        Some(120.0)
    );
}
