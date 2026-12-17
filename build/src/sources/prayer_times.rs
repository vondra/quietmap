//! The five daily prayer times by the standard astronomical algorithm (PrayTimes.org, H.
//! Zarrabi-Zadeh; research 2026-10-04: within a few minutes of Diyanet's, JAKIM's and Kemenag's
//! published tables), and the share of the year each call falls in the day, evening and night
//! period on the clocks of its place. Fajr begins at a set solar depression before sunrise, Dhuhr
//! at solar noon, Asr when a shadow is its object's length (Hanafi practice: twice) plus its noon
//! shadow, Maghrib at sunset, Isha at a set depression after sunset or a set time after Maghrib.
//! Where twilight never gets that deep (summer above about 48 N), Fajr and Isha take the angle's
//! sixtieth part of the night from sunrise and sunset (the angle-based rule).

use crate::period::{period_in, period_seconds};
use chrono_tz::Tz;

/// How a country's authority sets Fajr and Isha, its Asr shadow factor and the margins (minutes)
/// its tables add to the astronomical times (Fajr, Dhuhr, Asr, Maghrib, Isha).
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub struct Method {
    pub fajr_angle: f64,
    pub isha: Isha,
    pub asr_factor: f64,
    pub margins_min: [f64; 5],
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub enum Isha {
    Angle(f64),
    MinutesAfterMaghrib(f64),
}

/// The Muslim World League's 18 and 17 degrees, Asr at one shadow.
#[cfg(test)]
pub const WORLD_LEAGUE: Method = Method {
    fajr_angle: 18.0,
    isha: Isha::Angle(17.0),
    asr_factor: 1.0,
    margins_min: [0.0; 5],
};

/// A sun's declination (degrees) and equation of time (hours) at a Julian date.
fn sun(julian_date: f64) -> (f64, f64) {
    let d = julian_date - 2_451_545.0;
    let g = (357.529 + 0.985_600_28 * d).to_radians();
    let q = 280.459 + 0.985_647_36 * d;
    let l = (q + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let e = (23.439 - 0.000_000_36 * d).to_radians();
    let right_ascension = (e.cos() * l.sin()).atan2(l.cos()).to_degrees() / 15.0;
    let declination = (e.sin() * l.sin()).asin().to_degrees();
    let equation = q / 15.0 - right_ascension.rem_euclid(24.0);
    (declination, (equation + 12.0).rem_euclid(24.0) - 12.0)
}

/// Hours from noon until the sun stands `altitude` degrees high (negative below the horizon); NaN
/// when it never does.
fn hours_from_noon(altitude: f64, lat: f64, declination: f64) -> f64 {
    let (phi, delta) = (lat.to_radians(), declination.to_radians());
    let cosine =
        (altitude.to_radians().sin() - phi.sin() * delta.sin()) / (phi.cos() * delta.cos());
    if cosine.abs() > 1.0 {
        f64::NAN
    } else {
        cosine.acos().to_degrees() / 15.0
    }
}

/// The five times (UTC hours of the day; Fajr, Dhuhr, Asr, Maghrib, Isha) on the day beginning at
/// `day_unix` (00:00 UTC) at (`lat`, `lon`), each with the sun of its own hour (two passes from
/// solar-time guesses); `None` when the sun neither rises nor sets.
pub fn prayer_hours(day_unix: i64, lat: f64, lon: f64, method: &Method) -> Option<[f64; 5]> {
    let midnight_jd = day_unix as f64 / 86_400.0 + 2_440_587.5;
    let sun_at = |hours: f64| sun(midnight_jd + hours / 24.0);
    let noon_at = |hours: f64| 12.0 - lon / 15.0 - sun_at(hours).1;
    let span_at = |altitude: f64, hours: f64| hours_from_noon(altitude, lat, sun_at(hours).0);
    let asr_span_at = |hours: f64| {
        let declination = sun_at(hours).0;
        let shadow = method.asr_factor + (lat - declination).to_radians().abs().tan();
        hours_from_noon((1.0 / shadow).atan().to_degrees(), lat, declination)
    };
    // Fajr, sunrise, Dhuhr, Asr, sunset, Isha: guesses at local solar 05, 06, 12, 13, 18, 18 h.
    let mut times = [5.0, 6.0, 12.0, 13.0, 18.0, 18.0].map(|hour| hour - lon / 15.0);
    for _ in 0..2 {
        let [fajr, sunrise, noon, asr, sunset, isha] = times;
        let next = [
            noon_at(fajr) - span_at(-method.fajr_angle, fajr),
            noon_at(sunrise) - span_at(-0.833, sunrise),
            noon_at(noon),
            noon_at(asr) + asr_span_at(asr),
            noon_at(sunset) + span_at(-0.833, sunset),
            match method.isha {
                Isha::Angle(angle) => noon_at(isha) + span_at(-angle, isha),
                Isha::MinutesAfterMaghrib(_) => isha,
            },
        ];
        for (time, value) in times.iter_mut().zip(next) {
            if value.is_finite() {
                *time = value;
            }
        }
        if let Isha::MinutesAfterMaghrib(minutes) = method.isha {
            times[5] = times[4] + minutes / 60.0;
        }
    }
    let [fajr, sunrise, noon, asr, sunset, isha] = times;
    if span_at(-0.833, noon).is_nan() {
        return None;
    }
    // Twilight too shallow or too long: the angle's sixtieth part of the night.
    let night = 24.0 - (sunset - sunrise);
    let portion = |angle: f64| angle / 60.0 * night;
    let fajr = if span_at(-method.fajr_angle, fajr).is_nan()
        || sunrise - fajr > portion(method.fajr_angle)
    {
        sunrise - portion(method.fajr_angle)
    } else {
        fajr
    };
    let isha = match method.isha {
        Isha::Angle(angle) if span_at(-angle, isha).is_nan() || isha - sunset > portion(angle) => {
            sunset + portion(angle)
        }
        _ => isha,
    };
    let margins = method.margins_min.map(|minutes| minutes / 60.0);
    Some([
        fajr + margins[0],
        noon + margins[1],
        asr + margins[2],
        sunset + margins[3],
        isha + margins[4],
    ])
}

/// Each call's events a day and seconds sounding a day in the day, evening and night period on
/// the clocks of `zone` over the year (Fajr, Dhuhr, Asr, Maghrib, Isha): the event in the period
/// its prayer time falls in, its sound from `sounding.0` seconds before the prayer time for
/// `sounding.1` seconds (a recitation before the call); a day the sun neither rises nor sets has no
/// calls.
pub fn call_periods(
    days: &[i64],
    (lat, lon): (f64, f64),
    zone: &Tz,
    method: &Method,
    sounding: [(f64, f64); 5],
) -> [([f64; 3], [f64; 3]); 5] {
    let mut periods = [([0.0; 3], [0.0; 3]); 5];
    for &day_unix in days {
        let Some(hours) = prayer_hours(day_unix, lat, lon, method) else {
            continue;
        };
        for (call, hour) in hours.iter().enumerate() {
            let instant = day_unix as f64 + hour * 3_600.0;
            let (lead_s, length_s) = sounding[call];
            let (events, seconds) = &mut periods[call];
            events[usize::from(period_in(zone, instant))] += 1.0;
            for (sum, part) in
                seconds
                    .iter_mut()
                    .zip(period_seconds(zone, instant - lead_s, length_s))
            {
                *sum += part;
            }
        }
    }
    let days = days.len().max(1) as f64;
    periods.map(|(events, seconds)| (events.map(|e| e / days), seconds.map(|s| s / days)))
}

#[cfg(test)]
#[path = "prayer_times_tests.rs"]
mod tests;
