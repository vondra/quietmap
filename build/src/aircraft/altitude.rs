//! Altitude of every sample above EGM2008, the terrain's datum. Measured on three days (160,021
//! lift-offs and touchdowns on runways, 7.2 M samples of 5 % of the aircraft): readsb's geometric
//! altitude is ellipsoidal for 94 % of aircraft (minus the geoid it lands p5 -4.6, median +3.9,
//! p95 +17.8 m on the runway, the aircraft being a few metres up), the rest report mean sea level.
//! The rule per sample: barometric altitude plus an offset, the offset being (1) the sample's own
//! geometric minus geoid minus barometric where plausible (within 300 m + 6 % of the pressure
//! altitude, within 100 m of the regional offset of (3) where there is one, and within 100 m of the
//! running median of +-5 such samples); (2) between a flight's plausible offsets, linear in time,
//! and beyond its first and last the nearest, up to 2 minutes from a plausible offset (a 60 s gap
//! errs p5 -16, p95 +15 m below 1,000 m); (3) elsewhere the median offset of at least two aircraft
//! in the same 1 degree cell, UTC hour and 500 m pressure band whose two middle aircraft agree
//! within 100 m (p5 -23, p95 +30 m below 1,000 m); (4) else none (barometric alone errs p5 -96, p95
//! +145 m below 10,000 ft). A surface report sits on the terrain. An altitude sent only as
//! geometric has no pressure offset: (1) does not check it against (3), and (3) does not count it.

use super::dem::{LastSquare, TerrainHeights};
use super::filters::point_is_sane;
use super::geoid::Geoid;
use super::trace::TracePoint;
use rayon::prelude::*;
use std::collections::HashMap;

pub const M_PER_FT: f32 = 0.3048;
/// A geometric sample further than this from the running median offset of its neighbours is a
/// bad velocity-message delta (0.05 % of samples). Further than this from the regional offset of
/// the other aircraft around it, it is no weather either: on four days the samples per metre of
/// that distance fall 2,000-fold from 0 to 100 m (p99 51-53 m in every pressure band) and then lie
/// nearly flat out to 300 m, where spoofed and jammed GNSS altitudes are (a wide-body's 449 m
/// under its neighbours' at 11.6 km over Bohemia, held 77 minutes down to 15 m over Kew).
const PLAUSIBLE_OFFSET_DEVIATION_M: f32 = 100.0;
/// A flight's own offset reaches this far in time from its nearest plausible sample. Hidden from
/// 9 M plausible samples below 3,000 m on four days, the linear interpolation across a gap errs
/// p95 30 m at 2 minutes from the nearest sample left and 38 m at 2.5, the regional offset of the
/// other aircraft 31 m, none 147 m: the offset changes with the pressure altitude (a median 300 m
/// of climb or descent in 2 minutes). Beyond a flight's last sample the held offset errs more (p95
/// 53 m at 2 minutes).
const OWN_OFFSET_REACH_S: f64 = 120.0;
/// True minus pressure altitude beyond 300 m + 6 % of the pressure altitude is no weather: the
/// measured p0.1-p99.9 are -200..+158 m below 500 m, -316..+302 m at 2-4 km, -597..+696 m at
/// 7-10 km; beyond lie clusters at +-760 and -960 m (a saturated GNSS-minus-baro field) and zeros.
const OFFSET_BOUND_AT_ZERO_M: f32 = 300.0;
const OFFSET_BOUND_PER_PRESSURE_M: f32 = 0.06;
const OFFSET_MEDIAN_HALF_WINDOW: usize = 5;
/// A surface report and an airborne sample this close are a lift-off or a touchdown.
const TRANSITION_MAX_GAP_S: f64 = 3.0;
/// The geometric sample of a transition may lie this far into the air, carried by the barometric
/// difference.
const TRANSITION_GEOMETRIC_REACH_S: f64 = 30.0;
/// Where the geoid is flatter than this, the two datums differ too little to tell (or to matter).
const DATUM_DECISIVE_UNDULATION_M: f64 = 10.0;
/// Mean sea level needs two transitions: one can be a stale reading. Held out on 100,649
/// transitions of three days, deciding from the aircraft's other transitions cuts the share of
/// runway residuals beyond 20 m from 4.8 % (always ellipsoid) to 3.7 % (p95 19.1 to 16.4 m).
const DATUM_MIN_TRANSITIONS: usize = 2;
const REGIONAL_BAND_M: f32 = 500.0;
const REGIONAL_MIN_AIRCRAFT: usize = 2;

/// A trace point with the terrain under it and its altitude above EGM2008.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub point: TracePoint,
    pub terrain_m: f32,
    pub altitude_m: f32,
    /// `altitude_m - terrain_m`; 0 on a surface report.
    pub height_m: f32,
}

/// How an aircraft's geometric altitude is referenced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometricDatum {
    Ellipsoid,
    MeanSeaLevel,
}

/// What a flight's altitudes rest on (the flight table's `altitude_source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltitudeSource {
    Geometric = 0,
    Regional = 1,
    Barometric = 2,
}

/// Terrain height under a trace point.
pub fn terrain_m(
    terrain: &TerrainHeights,
    point: &TracePoint,
    last: &mut LastSquare,
) -> Result<f32, String> {
    terrain.height_m(f64::from(point.lat), f64::from(point.lon), last)
}

/// True minus pressure altitude of an airborne sample with a geometric altitude, metres.
fn own_offset_m(point: &TracePoint, datum: GeometricDatum, geoid: &Geoid) -> Option<f32> {
    let barometric = point.airborne_altitude_ft()? * M_PER_FT;
    let geometric = point.geometric_altitude_ft * M_PER_FT;
    if !geometric.is_finite() || !barometric.is_finite() {
        return None;
    }
    let undulation = match datum {
        GeometricDatum::Ellipsoid => {
            geoid.undulation_m(f64::from(point.lat), f64::from(point.lon)) as f32
        }
        GeometricDatum::MeanSeaLevel => 0.0,
    };
    let offset = geometric - undulation - barometric;
    let bound = OFFSET_BOUND_AT_ZERO_M + OFFSET_BOUND_PER_PRESSURE_M * barometric.max(0.0);
    (offset.abs() <= bound).then_some(offset)
}

/// The aircraft's datum from its lift-offs and touchdowns: mean sea level where that explains the
/// geometric altitude on the ground better than the ellipsoid does, else the ellipsoid.
pub fn geometric_datum(
    points: &[TracePoint],
    geoid: &Geoid,
    mut terrain_at: impl FnMut(&TracePoint) -> Result<f32, String>,
) -> Result<GeometricDatum, String> {
    let (mut ellipsoid, mut sea_level, mut undulations) = (Vec::new(), Vec::new(), Vec::new());
    for index in 1..points.len() {
        let (a, b) = (&points[index - 1], &points[index]);
        if b.timestamp - a.timestamp > TRANSITION_MAX_GAP_S
            || a.is_surface_report() == b.is_surface_report()
        {
            continue;
        }
        let (edge, step): (usize, isize) = if a.is_surface_report() {
            (index, 1)
        } else {
            (index - 1, -1)
        };
        let edge_point = &points[edge];
        let mut cursor = edge as isize;
        let geometric = loop {
            let Some(point) = points
                .get(cursor as usize)
                .filter(|p| !p.is_surface_report())
            else {
                break None;
            };
            if (point.timestamp - edge_point.timestamp).abs() > TRANSITION_GEOMETRIC_REACH_S {
                break None;
            }
            if point.geometric_altitude_ft.is_finite() {
                break Some(
                    point.geometric_altitude_ft - (point.altitude_ft - edge_point.altitude_ft),
                );
            }
            cursor += step;
        };
        let Some(geometric_ft) = geometric.filter(|g| g.is_finite()) else {
            continue;
        };
        let terrain = f64::from(terrain_at(edge_point)?);
        let undulation = geoid.undulation_m(f64::from(edge_point.lat), f64::from(edge_point.lon));
        let geometric_m = f64::from(geometric_ft * M_PER_FT);
        ellipsoid.push((geometric_m - undulation - terrain).abs());
        sea_level.push((geometric_m - terrain).abs());
        undulations.push(undulation.abs());
    }
    if undulations.len() < DATUM_MIN_TRANSITIONS
        || median(&mut undulations) < DATUM_DECISIVE_UNDULATION_M
    {
        return Ok(GeometricDatum::Ellipsoid);
    }
    Ok(if median(&mut sea_level) < median(&mut ellipsoid) {
        GeometricDatum::MeanSeaLevel
    } else {
        GeometricDatum::Ellipsoid
    })
}

fn median<T: Copy + PartialOrd>(values: &mut [T]) -> T {
    let middle = values.len() / 2;
    *values
        .select_nth_unstable_by(middle, |a, b| {
            a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
        })
        .1
}

/// The median true-minus-pressure offset of the day's aircraft per 1 degree cell, UTC hour and
/// 500 m pressure band, each aircraft counted once per cell. A cell whose two middle aircraft
/// disagree by more than [`PLAUSIBLE_OFFSET_DEVIATION_M`] has none: a disagreeing pair is no
/// consensus, and its upper one would overrule the lower one's own offset.
pub struct RegionalOffsets {
    offset_m: HashMap<u64, f32>,
}

fn regional_key(point: &TracePoint, barometric_m: f32) -> u64 {
    let hour = (point.timestamp / 3600.0).floor() as u64;
    let lat = (f64::from(point.lat).floor() + 90.0).clamp(0.0, 180.0) as u64;
    let lon = (f64::from(point.lon).floor() + 180.0).clamp(0.0, 360.0) as u64;
    let band = ((barometric_m / REGIONAL_BAND_M).floor() + 8.0).clamp(0.0, 255.0) as u64;
    (hour << 32) | (lat << 20) | (lon << 8) | band
}

impl RegionalOffsets {
    /// From every (trace points, datum) of the day.
    pub fn build(traces: &[(&[TracePoint], GeometricDatum)], geoid: &Geoid) -> Self {
        let mut per_aircraft: Vec<(u64, f32)> = traces
            .par_iter()
            .flat_map_iter(|&(points, datum)| {
                let mut offsets: Vec<(u64, f32)> = points
                    .iter()
                    .filter(|point| point_is_sane(point) && !point.is_geometric_only())
                    .filter_map(|point| {
                        let offset = own_offset_m(point, datum, geoid)?;
                        Some((regional_key(point, point.altitude_ft * M_PER_FT), offset))
                    })
                    .collect();
                offsets.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
                offsets
                    .chunk_by(|a, b| a.0 == b.0)
                    .map(|cell| cell[cell.len() / 2])
                    .collect::<Vec<_>>()
            })
            .collect();
        per_aircraft.par_sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let offset_m = per_aircraft
            .chunk_by(|a, b| a.0 == b.0)
            .filter(|cell| {
                let (lower, upper) = (cell[(cell.len() - 1) / 2].1, cell[cell.len() / 2].1);
                cell.len() >= REGIONAL_MIN_AIRCRAFT && upper - lower <= PLAUSIBLE_OFFSET_DEVIATION_M
            })
            .map(|cell| (cell[0].0, cell[cell.len() / 2].1))
            .collect();
        RegionalOffsets { offset_m }
    }

    fn offset_m(&self, point: &TracePoint, barometric_m: f32) -> Option<f32> {
        self.offset_m
            .get(&regional_key(point, barometric_m))
            .copied()
    }

    pub fn cells(&self) -> usize {
        self.offset_m.len()
    }
}

/// The samples of one flight and what their altitudes rest on. `terrain_m` is parallel to `points`.
pub fn samples(
    points: &[TracePoint],
    terrain_m: &[f32],
    datum: GeometricDatum,
    geoid: &Geoid,
    regional: &RegionalOffsets,
) -> (Vec<Sample>, AltitudeSource) {
    let own: Vec<Option<f32>> = points
        .iter()
        .map(|point| {
            let offset = own_offset_m(point, datum, geoid)?;
            let agrees = |regional: f32| (offset - regional).abs() <= PLAUSIBLE_OFFSET_DEVIATION_M;
            (point.is_geometric_only()
                || regional
                    .offset_m(point, point.altitude_ft * M_PER_FT)
                    .is_none_or(agrees))
            .then_some(offset)
        })
        .collect();
    let with_geometric: Vec<usize> = (0..points.len()).filter(|&i| own[i].is_some()).collect();
    let mut plausible: Vec<(f64, f32)> = Vec::with_capacity(with_geometric.len());
    let mut window = Vec::with_capacity(2 * OFFSET_MEDIAN_HALF_WINDOW + 1);
    for (k, &index) in with_geometric.iter().enumerate() {
        let low = k.saturating_sub(OFFSET_MEDIAN_HALF_WINDOW);
        let high = (k + OFFSET_MEDIAN_HALF_WINDOW + 1).min(with_geometric.len());
        window.clear();
        window.extend(with_geometric[low..high].iter().filter_map(|&i| own[i]));
        let offset = own[index].unwrap_or(0.0);
        if (offset - median(&mut window)).abs() <= PLAUSIBLE_OFFSET_DEVIATION_M {
            plausible.push((points[index].timestamp, offset));
        }
    }
    let (mut own_hits, mut regional_hits, mut airborne) = (0usize, 0usize, 0usize);
    let samples = points
        .iter()
        .zip(terrain_m)
        .map(|(point, &terrain)| {
            let Some(barometric_ft) = point.airborne_altitude_ft() else {
                return Sample {
                    point: *point,
                    terrain_m: terrain,
                    altitude_m: terrain,
                    height_m: 0.0,
                };
            };
            airborne += 1;
            let barometric = barometric_ft * M_PER_FT;
            let offset = if let Some(own) = own_offset_at(&plausible, point.timestamp) {
                own_hits += 1;
                own
            } else {
                let regional = regional.offset_m(point, barometric);
                regional_hits += usize::from(regional.is_some());
                regional.unwrap_or(0.0)
            };
            let altitude = barometric + offset;
            Sample {
                point: *point,
                terrain_m: terrain,
                altitude_m: altitude,
                height_m: altitude - terrain,
            }
        })
        .collect();
    let source = if own_hits > 0 {
        AltitudeSource::Geometric
    } else if airborne > 0 && 2 * regional_hits >= airborne {
        AltitudeSource::Regional
    } else {
        AltitudeSource::Barometric
    };
    (samples, source)
}

/// The flight's own offset at `timestamp`: exact at a plausible sample, linear in time between
/// two, the nearest beyond the ends; none further than [`OWN_OFFSET_REACH_S`] from every plausible
/// sample. `plausible` is in time order.
fn own_offset_at(plausible: &[(f64, f32)], timestamp: f64) -> Option<f32> {
    let after = plausible.partition_point(|&(t, _)| t < timestamp);
    let (before, next) = (
        after.checked_sub(1).map(|i| plausible[i]),
        plausible.get(after).copied(),
    );
    let near = |sample: Option<(f64, f32)>| {
        sample.is_some_and(|(t, _)| (t - timestamp).abs() <= OWN_OFFSET_REACH_S)
    };
    match (before, next) {
        _ if !near(before) && !near(next) => None,
        (_, Some((t, offset))) if t == timestamp => Some(offset),
        (Some((t0, a)), Some((t1, b))) => Some(a + (b - a) * ((timestamp - t0) / (t1 - t0)) as f32),
        (Some((_, offset)), None) | (None, Some((_, offset))) => Some(offset),
        (None, None) => None,
    }
}

#[cfg(test)]
#[path = "altitude_tests.rs"]
pub(crate) mod tests;
