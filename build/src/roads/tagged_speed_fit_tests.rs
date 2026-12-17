//! Tests for `tagged_speed_fit`.

use super::*;
#[test]
fn a_sparse_cell_is_unknown_and_the_mapped_built_up_cell_selects_the_median() {
    let country = u16::from_le_bytes(*b"CZ");
    let values = Histogram::from([
        ((country, 9, 1, 50), 20),
        ((country, 9, 1, 90), 10),
        ((country, 9, 2, 30), 29),
    ]);
    assert_eq!(medians(&values)[&country][7], [50, 0]);
}

/// A primary posted 5 km/h is no sign and counts in no cell (Comoros' rural tertiary roads
/// took their 6 km/h median from such rows in 2024); posted 50 it counts, derestricted it does not.
#[test]
fn a_posted_value_that_is_no_sign_counts_in_no_cell() {
    let mut road = crate::roads::tests::road(1);
    road.country.0 = u16::from_le_bytes(*b"KM");
    road.class = 2;
    let mut counts = |speed: u8| {
        road.speed_limit = speed;
        counts_as_signed(&road, 140)
    };
    assert!(counts(50));
    assert!(!counts(5));
    assert!(!counts(super::super::signs::DERESTRICTED_CODE));
    assert!(!counts(0));
}
