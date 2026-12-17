//! Tests for `coverage`.

use super::*;
#[test]
fn coverage_preserves_dates_and_rejects_bits_outside_the_window() {
    let first = Coverage::from_days(&[true, true, false, false]).unwrap();
    assert_eq!(first.missing_fraction(), 0.5);
    assert!(first.contains(1));
    assert!(!first.contains(2));
    assert_eq!(Coverage::default().missing_fraction(), 0.0);
    assert!(
        Coverage {
            window_days: 1,
            covered: [2, 0, 0, 0, 0, 0]
        }
        .validate()
        .is_err()
    );
}
