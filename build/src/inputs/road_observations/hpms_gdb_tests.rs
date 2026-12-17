//! Tests for `hpms_gdb`.

#[test]
fn modeled_or_unspecified_aadt_does_not_train_the_count_model() {
    for code in [Some("A"), Some("C")] {
        assert!(super::actual_count(code));
    }
    for code in [Some("B"), Some("D"), Some("E"), None] {
        assert!(!super::actual_count(code));
    }
}
