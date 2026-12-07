//! Open-air leisure areas (courts, pitches, playgrounds, terraces, car parks) by the settlement
//! area law over their polygon. Levels are annual: an active sound power minus a stated season and
//! duty cut (dev4 settlement v2; END does not model sport). Motorsport as dev4 built it is dropped
//! and emits nothing; a shooting range emits by its shots ([`super::shooting`]).

use super::settlement::area_law_lw_dba;
use super::spectrum::SoundPower;
use crate::bands::BANDS;

/// Leisure class ids of `leisure.arrow` (`leisure_v5`).
pub const PITCH: u8 = 0;
pub const PADEL: u8 = 1;
pub const TENNIS: u8 = 2;
pub const BASKETBALL: u8 = 3;
pub const PLAYGROUND: u8 = 4;
pub const POOL: u8 = 5;
pub const OUTDOOR_SEATING: u8 = 6;
pub const STADIUM: u8 = 7;
pub const CAR_PARK: u8 = 8;
pub const CAR_PARK_STREET: u8 = 9;
pub const MOTORSPORT: u8 = 10;
pub const SHOOTING: u8 = 11;
/// Floodlit artificial-turf pitch.
pub const ARTIFICIAL_TURF_PITCH: u8 = 12;

/// The plant floor all leisure areas share; the per-m2 term carries the level.
const LEISURE_FLOOR_DBA: f64 = 40.0;
/// Pitches count at most 10 ha (8,739 pitches over 10 ha, 413 over 100 ha, are ski runs and trail
/// networks; one read 40 dB inside a desert singletrack).
pub const PITCH_AREA_CAP_M2: f64 = 100_000.0;
/// Courts, playgrounds, pools and terraces count at most the 99th percentile of their class's
/// mapped polygons (dev4's leisure rows of 2026: 17,383 padel, 589,603 tennis, 367,089 ball-court,
/// 1,033,330 playground, 98,344 pool and 377,973 terrace polygons; evidence 2026-11-12, data-1). A
/// 46 ha dog run mapped as a playground, 15 ha of Ipanema's beach as a tennis court and Toronto's
/// 46 ha motorboat exclusion zone as a pool read 40-49 dB Lden beside them; a mapped terrace of
/// 6.9 ha seated 5,800 guests.
const PADEL_AREA_CAP_M2: f64 = 9_860.0;
const TENNIS_AREA_CAP_M2: f64 = 4_440.0;
const BALL_COURT_AREA_CAP_M2: f64 = 2_450.0;
const PLAYGROUND_AREA_CAP_M2: f64 = 6_280.0;
const POOL_AREA_CAP_M2: f64 = 24_900.0;
const TERRACE_AREA_CAP_M2: f64 = 760.0;

/// A class's area law with its reference footprint (the area of a node without a polygon).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeisureProfile {
    pub lw_per_m2_dba: f64,
    pub reference_area_m2: f64,
    pub spectrum_db: [f64; BANDS],
    pub evening_offset_db: f64,
    pub night_offset_db: f64,
    /// How far over its annual mean the area sounds while in use (dB): the season and duty cut
    /// its mean took from its active anchor, so it is heard at the anchor for that share of the
    /// time; 0 for a car park, heard in its movements.
    pub in_use_db: f64,
    /// Lot area per parking space: car parks add the parking study's searching traffic.
    pub m2_per_parking_space: Option<f64>,
    /// The largest area the law counts.
    pub area_cap_m2: f64,
}

const fn profile(
    per_m2: f64,
    reference_m2: f64,
    spectrum: [f64; BANDS],
    evening: f64,
    night: f64,
    area_cap_m2: f64,
) -> LeisureProfile {
    LeisureProfile {
        lw_per_m2_dba: per_m2,
        reference_area_m2: reference_m2,
        spectrum_db: spectrum,
        evening_offset_db: evening,
        night_offset_db: night,
        in_use_db: SEASON_AND_DUTY_DB,
        m2_per_parking_space: None,
        area_cap_m2,
    }
}

/// The season and duty cut of courts, playgrounds, pools and terraces from their active anchors
/// (below): in use 10^-0.9, an eighth, of the day.
const SEASON_AND_DUTY_DB: f64 = 9.0;
/// A grass pitch's cut, 4 h of a week's 84 by day for 40 weeks; a booked artificial one's, 30.6 h.
const GRASS_PITCH_IN_USE_DB: f64 = 14.4;
const ARTIFICIAL_PITCH_IN_USE_DB: f64 = 4.4;
/// A stadium's, its match days.
const STADIUM_IN_USE_DB: f64 = 12.0;

const PLAYERS: [f64; BANDS] = [-2.0, -1.0, 0.0, 1.0, 1.0, 0.0, -2.0, -4.0];
/// Movements a parking space sees in a day at the car-park rates below (0.40 an hour 06-22, 0.05
/// 22-06).
pub const PARKING_MOVEMENTS_PER_SPACE_DAY: f64 = 16.0 * 0.40 + 8.0 * 0.05;
/// A parking movement's sound power while it sounds (dB(A)): the parking study's 63 dB(A) of one
/// movement an hour held for 4.0 s, 63 + 10 lg(3600 / 4.0). That is a car's accelerated departure
/// at its peak (the study's Tab. 35: 67 dB(A) at 7.5 m, 92.5 dB(A) of power), the bulk of a
/// movement's energy; Hepworth Acoustics' car parks at 10 m (report 21911.02 Table 2) hold an
/// engine start and pull-away's energy at its peak as long (SEL 71, LAmax 65: 10^0.6 s; a door's
/// closing, SEL 69 and LAmax 72, half a second). A lot's searching traffic lengthens its movements
/// at this power.
pub const PARKING_MOVEMENT_DBA: f64 = 92.54;

/// Parkplatzlaermstudie Tab. 25: A-weighted bands of parking movements, turned Z-weighted.
const CAR_PARK_SPECTRUM: [f64; BANDS] = [8.5, -1.0, -4.2, -5.5, -5.3, -5.8, -10.4, -18.5];

/// The area-law profile of a class; `None` for motorsport, shooting and unknown ids.
///
/// Active anchors minus about 9 dB of season and duty: padel 90 (padelcreations, Higgins),
/// tennis 84 (TU Muenchen), basketball tennis - 6, playground and pool estimates, outdoor
/// seating 71 dB(A) per guest (Laermfibel, VDI 3770), stadium match days only (-12). Pitches:
/// 58 dB LAeq,1h at 10 m (Sport England AGP) over 100 x 64 m is 59.8 dB(A)/m2 active; grass is
/// played 4 h by day and 1 h in summer evenings a week for 40 weeks, a booked artificial pitch
/// 40 h a week all year (26 day, 8 evening of 34 peak hours); both are dark at night. Car parks
/// (Parkplatzlaermstudie, LfU Bayern 2007): 63 dB(A) per space and movement, 0.40 movements per
/// space and hour by day (06-22) and 0.05 by night, 23.8 m2 per space on a lot and 13.3 on a
/// street strip (medians of OSM polygons with `capacity`), re-averaged onto 19-23 and 23-07.
/// Every area but a car park is heard in use, at its anchor for the share of the time its cut
/// leaves (`in_use_db`): a court played an eighth of the day is not a steady hum at its mean.
pub fn leisure_profile(class: u8) -> Option<LeisureProfile> {
    let car_park = |per_m2: f64, reference_m2: f64, m2_per_space: f64| LeisureProfile {
        in_use_db: 0.0,
        m2_per_parking_space: Some(m2_per_space),
        ..profile(
            per_m2,
            reference_m2,
            CAR_PARK_SPECTRUM,
            -1.1,
            -6.3,
            f64::INFINITY,
        )
    };
    let pitch = |per_m2: f64, evening: f64, in_use_db: f64| LeisureProfile {
        in_use_db,
        ..profile(per_m2, 7_000.0, PLAYERS, evening, -25.0, PITCH_AREA_CAP_M2)
    };
    Some(match class {
        PITCH => pitch(45.4, -1.2, GRASS_PITCH_IN_USE_DB),
        ARTIFICIAL_TURF_PITCH => pitch(55.4, -0.3, ARTIFICIAL_PITCH_IN_USE_DB),
        PADEL => profile(
            58.0,
            200.0,
            [-6.0, -4.0, -2.0, -1.0, 0.0, 1.0, 2.0, 1.0],
            0.0,
            -15.0,
            PADEL_AREA_CAP_M2,
        ),
        TENNIS => profile(
            50.0,
            260.0,
            [-5.0, -4.0, -2.0, -1.0, 0.0, 1.0, 1.0, 0.0],
            -3.0,
            -20.0,
            TENNIS_AREA_CAP_M2,
        ),
        BASKETBALL => profile(
            42.0,
            420.0,
            [-4.0, -3.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0],
            -3.0,
            -20.0,
            BALL_COURT_AREA_CAP_M2,
        ),
        PLAYGROUND => profile(
            48.0,
            200.0,
            [-3.0, -1.0, 1.0, 2.0, 1.0, 0.0, -2.0, -5.0],
            -5.0,
            -25.0,
            PLAYGROUND_AREA_CAP_M2,
        ),
        POOL => profile(
            50.0,
            400.0,
            [-3.0, -2.0, 0.0, 1.0, 1.0, 0.0, -2.0, -5.0],
            -5.0,
            -25.0,
            POOL_AREA_CAP_M2,
        ),
        OUTDOOR_SEATING => profile(
            55.0,
            12.0,
            [-2.0, -1.0, 1.0, 2.0, 1.0, 0.0, -3.0, -6.0],
            0.0,
            -15.0,
            TERRACE_AREA_CAP_M2,
        ),
        STADIUM => LeisureProfile {
            in_use_db: STADIUM_IN_USE_DB,
            ..profile(40.0, 7_000.0, PLAYERS, -3.0, -12.0, f64::INFINITY)
        },
        CAR_PARK => car_park(45.3, 1_000.0, 23.8),
        CAR_PARK_STREET => car_park(47.8, 100.0, 13.3),
        _ => return None,
    })
}

/// A leisure area of `class` over `area_m2`; `None` for classes without an area law.
pub fn leisure_sound_power(class: u8, area_m2: f64) -> Option<SoundPower> {
    let profile = leisure_profile(class)?;
    let counted_m2 = area_m2.min(profile.area_cap_m2);
    // Parkplatzlaermstudie Formula 3: K_D = 2.5 lg(B - 9) above ten spaces, the driving on a
    // lot's aisles while looking for a space. On a street that driving is the street's own traffic
    // (the road layer carries every trip end of the buildings around), so a street strip has only
    // the parking itself: manoeuvres, doors and starts.
    let searching_traffic_db = match profile.m2_per_parking_space {
        Some(per_space) if class != CAR_PARK_STREET && area_m2 / per_space > 10.0 => {
            2.5 * (area_m2 / per_space - 9.0).log10()
        }
        _ => 0.0,
    };
    Some(SoundPower {
        day_dba: area_law_lw_dba(LEISURE_FLOOR_DBA, profile.lw_per_m2_dba, counted_m2)
            + searching_traffic_db,
        spectrum_db: profile.spectrum_db,
        evening_offset_db: profile.evening_offset_db,
        night_offset_db: profile.night_offset_db,
    })
}

#[cfg(test)]
#[path = "leisure_tests.rs"]
mod tests;
