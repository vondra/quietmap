//! Shots a year as a sound power in the hours they are fired, and a civilian range's discipline.

use super::*;

const RIFLE: WeaponClass = WeaponClass {
    single_shot_dba: 139.0,
    spectrum_db: [-15.0, -7.3, -0.2, 2.4, 0.0, -4.4, -5.7, -7.0],
};

/// 20,000 rifle shots a year by day are 110.0 dB(A) over the day's seconds (the w7-sources pilot);
/// ten times the shots add 10 dB; no shots or shares that are none are silent.
#[test]
fn shots_spread_over_the_seconds_of_the_day() {
    let by_day = shooting_sound_power(&RIFLE, CIVILIAN_SHOTS_PER_YEAR, BY_DAY).unwrap();
    assert!((by_day.day_dba - 110.0).abs() < 0.05);
    assert_eq!(by_day.spectrum_db, RIFLE.spectrum_db);
    assert_eq!(
        (by_day.evening_offset_db, by_day.night_offset_db),
        (-50.0, -50.0)
    );
    let tenfold = shooting_sound_power(&RIFLE, 10.0 * CIVILIAN_SHOTS_PER_YEAR, BY_DAY).unwrap();
    assert!((tenfold.day_dba - by_day.day_dba - 10.0).abs() < 1e-9);
    for (shots, shares) in [
        (0.0, BY_DAY),
        (f64::NAN, BY_DAY),
        (f64::INFINITY, BY_DAY),
        (1_000.0, [0.5, 0.2, 0.1]),
        (1_000.0, [1.2, -0.2, 0.0]),
    ] {
        assert_eq!(shooting_sound_power(&RIFLE, shots, shares), None);
    }
}

/// A range that fires in the evening alone is a range: its evening carries the shots at the
/// rate of the evening's four hours, and its day and night are silent in effect.
#[test]
fn an_evening_only_schedule_is_heard_in_the_evening() {
    let evening = shooting_sound_power(&RIFLE, CIVILIAN_SHOTS_PER_YEAR, [0.0, 1.0, 0.0]).unwrap();
    let by_day = shooting_sound_power(&RIFLE, CIVILIAN_SHOTS_PER_YEAR, BY_DAY).unwrap();
    let evening_dba = evening.day_dba + evening.evening_offset_db;
    assert!((evening_dba - by_day.day_dba - 10.0 * 3f64.log10()).abs() < 1e-9);
    assert!((evening.loudest_dba() - evening_dba).abs() < 1e-9);
    assert!(evening.day_dba < evening_dba - 49.0 && evening.night_offset_db == -50.0);
}

/// Published firing hours move shots into the evening and the night: a twelfth of the shots in
/// the evening's four hours are a quarter of the day's rate, 6 dB under it; the year's energy is
/// the shots' whatever the hours.
#[test]
fn published_hours_share_the_shots_between_the_periods() {
    let shares = [0.9, 0.075, 0.025];
    let sound = shooting_sound_power(&RIFLE, 650_000.0, shares).unwrap();
    let rate = |period: usize| shares[period] / PERIOD_HOURS[period];
    assert!((sound.evening_offset_db - 10.0 * (rate(1) / rate(0)).log10()).abs() < 1e-9);
    assert!((sound.night_offset_db - 10.0 * (rate(2) / rate(0)).log10()).abs() < 1e-9);
    let offsets = [0.0, sound.evening_offset_db, sound.night_offset_db];
    let joules: f64 = (0..PERIODS)
        .map(|p| {
            10f64.powf((sound.day_dba + offsets[p]) / 10.0) * PERIOD_HOURS[p] * 3_600.0 * 365.0
        })
        .sum();
    let shots = 650_000.0 * 10f64.powf(RIFLE.single_shot_dba / 10.0);
    assert!((joules / shots - 1.0).abs() < 1e-9);
}

#[test]
fn shooting_subtype_reads_tags_then_the_name() {
    use ShootingSubtype::*;
    let tag = |value: &str| shooting_subtype(Some(value), &[], "");
    assert_eq!(
        (
            tag("rifle"),
            tag("pistol"),
            tag("clay-pigeon"),
            tag("skeet")
        ),
        (Rifle, Pistol, Shotgun, Shotgun)
    );
    assert_eq!(
        (tag("pistol;rifle"), tag("pistol;clay_pigeon")),
        (Rifle, Shotgun)
    );
    assert_eq!(
        (tag("archery"), tag("paintball"), tag("indoor_range")),
        (Silent, Silent, Silent)
    );
    assert_eq!(shooting_subtype(None, &["pistol"], ""), Pistol);
    let named = |name: &str| shooting_subtype(None, &[], name);
    assert_eq!(
        (named("Tatra clay"), named("Hodonice IPSC")),
        (Shotgun, Pistol)
    );
    assert_eq!(
        (named("Rifle and pistol club"), named("City archery club")),
        (Rifle, Silent)
    );
    assert_eq!((named("Strelnice"), named("")), (Rifle, Rifle));
    assert_eq!(
        [Rifle, Pistol, Shotgun, Silent].map(ShootingSubtype::weapon_class),
        [Some("rifle"), Some("pistol"), Some("shotgun"), None]
    );
}
