//! Tests for `prayer_times`.

use super::*;

/// Minutes past local midnight of `hour_utc` at UTC+`offset`.
fn local_minutes(hour_utc: f64, offset: f64) -> f64 {
    (hour_utc + offset).rem_euclid(24.0) * 60.0
}

/// Istanbul (Diyanet 18/17 with its margins: Dhuhr +5, Asr +4, Maghrib +7 minutes on the
/// year's average, research 2026-10-04) on 2026-10-04 at UTC+3 against Diyanet's own table:
/// imsak 05:32, Dhuhr 12:58, Asr 16:13, Maghrib 18:50, Isha 20:09.
#[test]
fn istanbul_matches_the_official_table() {
    let turkey = Method {
        margins_min: [0.0, 5.0, 4.0, 7.0, 0.0],
        ..WORLD_LEAGUE
    };
    let day = 1_791_072_000; // 2026-10-04 00:00 UTC
    let hours = prayer_hours(day, 41.0082, 28.9784, &turkey).unwrap();
    let official = [
        5.0 * 60.0 + 32.0,
        12.0 * 60.0 + 58.0,
        16.0 * 60.0 + 13.0,
        18.0 * 60.0 + 50.0,
        20.0 * 60.0 + 9.0,
    ];
    for (hour, official) in hours.iter().zip(official) {
        let error = local_minutes(*hour, 3.0) - official;
        assert!(error.abs() <= 2.5, "{hours:?}: {error} min");
    }
}

/// Jakarta's calls (Kemenag 20/18): Fajr always at night, Maghrib always by day, Isha mostly
/// in the evening (the research's official 2026 table: 12 % by day); Cologne's summer Isha
/// comes after 23:00 (the research's 30 % at night) and its Fajr is always before 07:00.
#[test]
fn calls_fall_in_their_periods_over_the_year() {
    let jakarta: Tz = "Asia/Jakarta".parse().unwrap();
    let kemenag = Method {
        fajr_angle: 20.0,
        isha: Isha::Angle(18.0),
        asr_factor: 1.0,
        margins_min: [2.5, 3.5, 2.4, 3.1, 2.4],
    };
    let calls = [(0.0, 180.0); 5];
    let shares = call_periods(
        &crate::source_tables::SourceTables::test_fixture().solar_days,
        (-6.2, 106.85),
        &jakarta,
        &kemenag,
        calls,
    )
    .map(|(e, _)| e);
    assert_eq!(shares[0], [0.0, 0.0, 1.0]);
    assert_eq!(shares[3], [1.0, 0.0, 0.0]);
    assert!(
        shares[4][0] > 0.03 && shares[4][0] < 0.25,
        "{:?}",
        shares[4]
    );
    let berlin: Tz = "Europe/Berlin".parse().unwrap();
    let cologne = call_periods(
        &crate::source_tables::SourceTables::test_fixture().solar_days,
        (50.94, 6.96),
        &berlin,
        &WORLD_LEAGUE,
        calls,
    )
    .map(|(e, _)| e);
    assert_eq!(cologne[0], [0.0, 0.0, 1.0]);
    assert!(
        cologne[4][2] > 0.2 && cologne[4][2] < 0.4,
        "{:?}",
        cologne[4]
    );
    assert_eq!(cologne[1], [1.0, 0.0, 0.0]);
}

/// A call sounds in the periods its minutes fall in, a recitation before it included: Jakarta's
/// Maghrib near 18:00 with ten minutes of recitation before it stays in the day; a sound from
/// 18:55 for ten minutes is five in the day and five in the evening.
#[test]
fn a_call_sounds_in_the_periods_its_minutes_fall_in() {
    let jakarta: Tz = "Asia/Jakarta".parse().unwrap();
    // 2026-10-04 11:55 UTC is 18:55 in Jakarta (UTC+7).
    let start = 1_791_072_000.0 + 11.0 * 3_600.0 + 55.0 * 60.0;
    assert_eq!(period_seconds(&jakarta, start, 600.0), [300.0, 300.0, 0.0]);
    assert_eq!(
        period_seconds(&jakarta, start + 4.0 * 3_600.0, 600.0),
        [0.0, 300.0, 300.0],
        "22:55, across 23:00"
    );
    assert_eq!(
        period_seconds(&jakarta, start - 12.0 * 3_600.0, 600.0),
        [300.0, 0.0, 300.0],
        "06:55, across 07:00"
    );
}
