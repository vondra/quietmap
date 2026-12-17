//! Tests for `period_shares`.

use super::*;

#[test]
fn every_country_period_row_sums_to_one() {
    let tables = SourceTables::test_fixture();
    assert!(tables.period_shares.values().count() > 0);
    for groups in tables.period_shares.values() {
        for shares in groups.iter().flatten() {
            assert!((shares.iter().sum::<f64>() - 1.0).abs() < 0.002);
        }
    }
}

#[test]
fn counted_countries_carry_less_evening_lorries_more_night_and_thailand_more_of_both() {
    let tables = SourceTables::test_fixture();
    let iso = |code: &[u8; 2]| u16::from_le_bytes(*code);
    // A German Landesstrasse: Baden-Wuerttemberg's counters.
    let cars = period_shares(tables, iso(b"DE"), 3, false);
    let lorries = period_shares(tables, iso(b"DE"), 3, true);
    assert!(cars[1] < 0.13 && cars[2] < 0.10, "{cars:?}");
    assert!(lorries[1] < cars[1] && lorries[2] > cars[2], "{lorries:?}");
    // Czechia has no counts by the hour and takes its region's.
    assert!(period_shares(tables, iso(b"CZ"), 5, false)[2] < 0.10);
    // Thailand's main roads run on at night.
    assert!(period_shares(tables, iso(b"TH"), 2, false)[2] > 0.17);
    // A country outside the measured regions keeps the default.
    assert_eq!(
        period_shares(tables, iso(b"BR"), 0, true),
        DEFAULT_PERIOD_SHARES[0]
    );
}
