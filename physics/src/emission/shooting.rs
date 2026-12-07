//! Shooting by shots a year: a civilian range's discipline or a military range's weapon classes,
//! each shot the single-shot energy of its class in the year's `weapon-classes` table (RIVM's
//! Defensie emission table), spread over the hours the range fires in.

use super::spectrum::SoundPower;
use crate::bands::{BANDS, PERIOD_HOURS, PERIODS};

/// The weapon class of small arms: an untyped civilian range's and a military range's whose
/// weapons no record names.
pub const SMALL_ARMS_CLASS: &str = "rifle";

/// One weapon class: the energy level of a single shot L_E (dB(A) re 1 pJ, the solid-angle mean of
/// the table's directions: shots are directional, the model has no direction) and its band shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaponClass {
    pub single_shot_dba: f64,
    pub spectrum_db: [f64; BANDS],
}

/// The classes of the civilian disciplines, which the year's `weapon-classes` table must hold.
pub const CIVILIAN_CLASSES: [&str; 3] = [SMALL_ARMS_CLASS, "pistol", "shotgun"];

/// A civilian range's loudest discipline; `Silent` for archery, paintball and air guns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShootingSubtype {
    Rifle,
    Pistol,
    Shotgun,
    Silent,
}

impl ShootingSubtype {
    /// The discipline's weapon class in the year's `weapon-classes` table; `None` when silent.
    pub fn weapon_class(self) -> Option<&'static str> {
        match self {
            ShootingSubtype::Rifle => Some(SMALL_ARMS_CLASS),
            ShootingSubtype::Pistol => Some("pistol"),
            ShootingSubtype::Shotgun => Some("shotgun"),
            ShootingSubtype::Silent => None,
        }
    }
}

fn tokens(value: &str) -> impl Iterator<Item = String> + '_ {
    value
        .split(';')
        .map(|token| token.trim().to_ascii_lowercase().replace(['-', ' '], "_"))
}

/// The discipline from the `shooting` tag, the `shooting:*` values, then the name: the loudest
/// firearm named wins (rifle over shotgun over pistol), a quiet discipline alone is silent and
/// an untyped range fires rifles.
pub fn shooting_subtype(shooting: Option<&str>, details: &[&str], name: &str) -> ShootingSubtype {
    let tags: Vec<String> = shooting
        .into_iter()
        .chain(details.iter().copied())
        .flat_map(tokens)
        .collect();
    let tagged = |words: &[&str]| tags.iter().any(|tag| words.contains(&tag.as_str()));
    let named = |words: &[&str]| {
        let name = name.to_ascii_lowercase();
        words.iter().any(|word| name.contains(word))
    };
    let shotgun = [
        "shotgun",
        "clay",
        "clay_pigeon",
        "claypigeon",
        "skeet",
        "trap",
    ];
    let pistol = ["pistol", "handgun", "ipsc"];
    let quiet = [
        "archery",
        "crossbow",
        "paintball",
        "airsoft",
        "laser",
        "laser_tag",
        "lasertag",
        "air_gun",
        "airgun",
        "air_rifle",
        "air_pistol",
        "blowgun",
        "indoor",
        "indoor_range",
        "virtual",
    ];
    if tagged(&["rifle"]) {
        ShootingSubtype::Rifle
    } else if tagged(&shotgun) {
        ShootingSubtype::Shotgun
    } else if tagged(&pistol) {
        ShootingSubtype::Pistol
    } else if tagged(&quiet) {
        ShootingSubtype::Silent
    } else if named(&["rifle"]) {
        ShootingSubtype::Rifle
    } else if named(&["clay", "skeet", "trap", "shotgun"]) {
        ShootingSubtype::Shotgun
    } else if named(&pistol) {
        ShootingSubtype::Pistol
    } else if named(&["archery", "crossbow", "paintball", "airsoft", "laser"]) {
        ShootingSubtype::Silent
    } else {
        ShootingSubtype::Rifle
    }
}

/// Shots a year of a civilian range without register data (dev4 default, the Zurich register
/// 64-ZH carries real counts).
pub const CIVILIAN_SHOTS_PER_YEAR: f64 = 20_000.0;
/// A range without published firing hours fires by day.
pub const BY_DAY: [f64; PERIODS] = [1.0, 0.0, 0.0];

/// A range's annual sound power: `shots_per_year` of `weapon`, the share `period_shares` of them
/// in the day, the evening and the night, each period's shots spread over its seconds of the year.
/// A period without shots is silent (a day without them the near-silence a day-less source
/// carries). `None` without a shot or with shares that are no shares.
pub fn shooting_sound_power(
    weapon: &WeaponClass,
    shots_per_year: f64,
    period_shares: [f64; PERIODS],
) -> Option<SoundPower> {
    let whole = period_shares.iter().sum::<f64>();
    let shares = period_shares.iter().all(|share| *share >= 0.0) && (whole - 1.0).abs() < 0.01;
    if !shares || !shots_per_year.is_finite() || shots_per_year <= 0.0 {
        return None;
    }
    let levels = std::array::from_fn(|period| {
        let seconds = PERIOD_HOURS[period] * 3_600.0 * 365.0;
        // No shots are the logarithm's minus infinity: silence.
        weapon.single_shot_dba
            + 10.0 * (shots_per_year * period_shares[period] / whole / seconds).log10()
    });
    SoundPower::of_period_means(levels, weapon.spectrum_db)
}

#[cfg(test)]
#[path = "shooting_tests.rs"]
mod tests;
