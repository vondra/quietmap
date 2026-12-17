//! Sources that sound in events (church bells, calls to prayer): how many a day and how many
//! seconds they sound in each period (day, evening, night), the energy they carry, and the point
//! source whose display fields let the popup's time levels sound it only in its share of each
//! period.

use super::Converted;
use super::cells::{Site, Z30Ring, push_site_points, site_points};
use super::{fields, group_key, object_key};
use physics::bands::{BANDS, PERIOD_HOURS};
use physics::emission::spectrum::SoundPower;
use serde_json::json;
use tiles::sources::{Attribute, GROUND_FROM_TERRAIN, Layer};

pub const DAY: usize = 0;
pub const EVENING: usize = 1;
pub const NIGHT: usize = 2;

/// Events a day, seconds sounding a day and the energy of a day (seconds times 10^(LW/10)) per
/// period.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventSchedule {
    pub events_per_day: [f64; 3],
    pub seconds: [f64; 3],
    pub energy: [f64; 3],
}

impl EventSchedule {
    /// `events` a day in `period`, each sounding `seconds` at `lw_dba`.
    pub fn add(&mut self, period: usize, events: f64, seconds: f64, lw_dba: f64) {
        self.events_per_day[period] += events;
        self.seconds[period] += events * seconds;
        self.energy[period] += events * seconds * 10f64.powf(lw_dba / 10.0);
    }

    /// Events a day by the period they start in, sounding `seconds` a day by the period each
    /// second falls in, at `lw_dba`.
    pub fn add_split(&mut self, events: [f64; 3], seconds: [f64; 3], lw_dba: f64) {
        for period in 0..3 {
            self.events_per_day[period] += events[period];
            self.seconds[period] += seconds[period];
            self.energy[period] += seconds[period] * 10f64.powf(lw_dba / 10.0);
        }
    }
}

fn level(energy: f64) -> f64 {
    if energy > 0.0 {
        10.0 * energy.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// The events' mean sound power per period (dB(A); day level, evening and night offsets, silence
/// minus infinity), their share of each period sounding and their sound power while sounding.
pub fn event_emission(
    schedule: &EventSchedule,
    spectrum_db: [f64; BANDS],
) -> (SoundPower, [f64; 3], f64) {
    let mean =
        std::array::from_fn::<f64, 3, _>(|p| schedule.energy[p] / (PERIOD_HOURS[p] * 3600.0));
    let duty = std::array::from_fn(|p| schedule.seconds[p] / (PERIOD_HOURS[p] * 3600.0));
    let day = level(mean[0]);
    let sounding: f64 = schedule.seconds.iter().sum();
    let while_sounding = level(schedule.energy.iter().sum::<f64>() / sounding);
    (
        SoundPower {
            day_dba: day,
            spectrum_db,
            evening_offset_db: level(mean[1]) - day,
            night_offset_db: level(mean[2]) - day,
        },
        duty,
        while_sounding,
    )
}

/// The events as one point source `height_m` above the ground at `point` (lat, lon), screened by
/// everything but `footprint_id`, listed as `label` under `name`, a part of `object` (the group key
/// of the building it belongs to) where there is one.
pub fn push_event_source(
    (point, height_m, footprint_id): ((f64, f64), f64, u64),
    (label, name): (&str, &str),
    (schedule, spectrum_db): (&EventSchedule, [f64; BANDS]),
    (key, object): (&str, Option<u64>),
    out: &mut Vec<Converted>,
) {
    let (sound, duty, while_sounding) = event_emission(schedule, spectrum_db);
    let decibels = |level: f64| (level * 10.0).round() / 10.0;
    let ring: Z30Ring = Vec::new();
    let site = Site {
        centroid: point,
        ring: &ring,
        area_m2: 1.0,
        single_point_up_to_m2: 1.0,
        cell_m: 1.0,
    };
    let attribute = Attribute {
        layer: Layer::Building,
        height_m,
        ground_percent: GROUND_FROM_TERRAIN,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id,
        group_key: group_key(&[label, key]),
        emission: sound.band_levels_db(),
        display: fields(json!([
            name,
            label,
            decibels(height_m),
            0,
            0,
            "",
            decibels(while_sounding),
            null,
            schedule.events_per_day.map(|e| (e * 100.0).round() / 100.0),
            duty.map(|d| (d * 1e5).round() / 1e5),
            object.map(object_key),
        ])),
    };
    push_site_points(&site_points(&site), 1.0, &attribute, out);
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
