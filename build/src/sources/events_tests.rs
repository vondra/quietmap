//! Tests for `events`.

use super::*;

/// Two events of 180 s a day at 114 dB(A) and one of 450 s a week: 424.3 s of the 12 hours, a
/// mean of 114 + 10 lg(424.3 / 43,200) = 93.9 dB(A); an empty evening is silent.
#[test]
fn events_average_over_their_period() {
    let mut schedule = EventSchedule::default();
    schedule.add(DAY, 2.0, 180.0, 114.0);
    schedule.add(DAY, 1.0 / 7.0, 450.0, 114.0);
    schedule.add(NIGHT, 1.0, 180.0, 114.0);
    let (sound, duty, sounding) = event_emission(&schedule, [0.0; BANDS]);
    assert!((sound.day_dba - 93.92).abs() < 0.01, "{}", sound.day_dba);
    assert!((duty[0] - (360.0 + 450.0 / 7.0) / 43_200.0).abs() < 1e-12);
    assert_eq!(sound.evening_offset_db, f64::NEG_INFINITY);
    assert!(
        (sound.night_offset_db - (10.0 * (180.0f64 / 28_800.0).log10() + 114.0 - 93.92)).abs()
            < 0.01
    );
    assert!((sounding - 114.0).abs() < 1e-9);
    assert_eq!(schedule.events_per_day, [2.0 + 1.0 / 7.0, 0.0, 1.0]);
}
