//! Tests for `period`.

use super::*;

/// 2023-01-02 00:00 UTC: 01:00 in Prague, 19:00 in New York, 09:00 in Tokyo.
#[test]
fn periods_follow_local_time() {
    let midnight_utc = 1_672_617_600.0;
    assert_eq!(period(midnight_utc, 50.08, 14.43), NIGHT);
    assert_eq!(period(midnight_utc, 40.71, -74.00), EVENING);
    assert_eq!(period(midnight_utc, 35.68, 139.69), DAY);
    assert_eq!(period(f64::NAN, 50.0, 14.0), NIGHT);
}

/// dev4's cache answered a whole 0.1 degree cell with its first visitor's zone: these two
/// points share cell 49.5/22.6 but lie in Poland and in Ukraine, an hour apart.
#[test]
fn a_zone_belongs_to_the_coordinate_not_to_its_cell() {
    assert_eq!(time_zone(49.500, 22.660).name(), "Europe/Warsaw");
    assert_eq!(time_zone(49.505, 22.665).name(), "Europe/Kyiv");
    let half_past_four_utc = 1_756_830_600.0;
    assert_eq!(period(half_past_four_utc, 49.500, 22.660), DAY);
    assert_eq!(period(half_past_four_utc, 49.505, 22.665), EVENING);
    assert_ne!(
        time_zone(80.0, -100.0),
        chrono_tz::UTC,
        "polar water takes a neighbour"
    );
}

#[test]
fn day_ids_count_from_2020_and_refuse_malformed_days() {
    assert_eq!(date_id("2020-01-01"), Ok(0));
    assert_eq!(date_id("2021-03-01"), Ok(366 + 31 + 28));
    assert_eq!(day_start("2025-09-02"), Ok(1_756_771_200));
    for bad in [
        "2025-02-30",
        "2025-13-01",
        "2025-1-1",
        "../2025-01-01",
        "9999-01-01",
    ] {
        assert!(date_id(bad).is_err(), "{bad}");
    }
}
