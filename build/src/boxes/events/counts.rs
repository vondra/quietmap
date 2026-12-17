//! Per-receiver peak moments and daily aircraft event counts across loudness bands.

use physics::bands::PERIODS;
pub use tiles::aircraft_events::{BANDS, EVENT_BANDS_DB};
use tiles::aircraft_events::{BandCell, EventCell};

/// A flight's moment at a receiver: its maximum level, the period it falls in and the aircraft's
/// height above the ground under the receiver (m; negative below it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peak {
    pub lmax_db: f64,
    pub period: u8,
    pub height_m: f64,
}

/// A flight's loudest moments of one day at one receiver: over its primary segments and over all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlightPeaks {
    pub designator: [u8; 4],
    pub helicopter: bool,
    primary: Option<Peak>,
    any: Option<Peak>,
}

pub(super) fn louder(a: Option<Peak>, b: Option<Peak>) -> Option<Peak> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.lmax_db > a.lmax_db { b } else { a }),
        (a, b) => a.or(b),
    }
}

impl FlightPeaks {
    pub fn new(designator: [u8; 4], helicopter: bool) -> Self {
        FlightPeaks {
            designator,
            helicopter,
            primary: None,
            any: None,
        }
    }

    /// Adds a segment's moment; `secondary` when only the secondary provider saw the segment.
    pub fn add(&mut self, peak: Peak, secondary: bool) {
        if !secondary {
            self.primary = louder(self.primary, Some(peak));
        }
        self.any = louder(self.any, Some(peak));
    }

    pub fn merge(&mut self, other: &FlightPeaks) {
        self.primary = louder(self.primary, other.primary);
        self.any = louder(self.any, other.any);
    }

    /// The moment that counts the flight at or above `threshold_db` and its weight: the primary
    /// segments' at the day's weight for them, else all segments' at the secondary's weight;
    /// none where that weight is 0 (the day lacks the role).
    fn counted(&self, threshold_db: f64, (primary, secondary): (f64, f64)) -> Option<(Peak, f64)> {
        let passes = |peak: Option<Peak>| peak.filter(|peak| peak.lmax_db >= threshold_db);
        match passes(self.primary) {
            Some(peak) => Some((peak, primary)),
            None => passes(self.any).map(|peak| (peak, secondary)),
        }
        .filter(|(_, weight)| *weight > 0.0)
    }
}

/// The table at one receiver, summed over days.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventCounts {
    /// Per band, flights an average day by period, and their weights times height (m).
    pub per_day: [[f64; PERIODS]; BANDS],
    pub height_sum: [f64; BANDS],
    /// Per band, each type's flights an average day (a few types a cell: a list).
    pub designators: [Vec<([u8; 4], f64)>; BANDS],
    /// Helicopters an average day in the lowest band.
    pub helicopters: f64,
}

fn add_type(list: &mut Vec<([u8; 4], f64)>, designator: [u8; 4], weight: f64) {
    match list.iter_mut().find(|(listed, _)| *listed == designator) {
        Some((_, sum)) => *sum += weight,
        None => list.push((designator, weight)),
    }
}

impl EventCounts {
    /// Counts one flight of a day whose primary and secondary segments weigh `weights`.
    pub fn add(&mut self, flight: &FlightPeaks, weights: (f64, f64)) {
        for (band, &threshold) in EVENT_BANDS_DB.iter().enumerate() {
            let Some((peak, weight)) = flight.counted(threshold, weights) else {
                continue;
            };
            self.per_day[band][usize::from(peak.period).min(PERIODS - 1)] += weight;
            self.height_sum[band] += weight * peak.height_m;
            add_type(&mut self.designators[band], flight.designator, weight);
            if band == 0 && flight.helicopter {
                self.helicopters += weight;
            }
        }
    }

    pub fn merge(&mut self, other: EventCounts) {
        for band in 0..BANDS {
            for period in 0..PERIODS {
                self.per_day[band][period] += other.per_day[band][period];
            }
            self.height_sum[band] += other.height_sum[band];
            for &(designator, weight) in &other.designators[band] {
                add_type(&mut self.designators[band], designator, weight);
            }
        }
        self.helicopters += other.helicopters;
    }

    /// Flights an average day in `band`.
    pub fn flights(&self, band: usize) -> f64 {
        self.per_day[band].iter().sum()
    }

    /// The mean height (m) of `band`'s flights, NaN without any.
    pub fn mean_height_m(&self, band: usize) -> f64 {
        self.height_sum[band] / self.flights(band)
    }

    /// The designator flying most of `band`'s flights (equal weights by the designator).
    pub fn top_designator(&self, band: usize) -> Option<[u8; 4]> {
        self.designators[band]
            .iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
            .map(|(designator, _)| *designator)
    }

    /// The cell a tile stores: per band the flights a day, those at night, their mean height and
    /// type.
    pub(super) fn cell(&self) -> EventCell {
        EventCell {
            bands: std::array::from_fn(|band| {
                let per_day = self.flights(band);
                BandCell {
                    per_day: per_day as f32,
                    night_per_day: self.per_day[band][PERIODS - 1] as f32,
                    height_m: if per_day > 0.0 {
                        self.mean_height_m(band)
                            .round()
                            .clamp(f64::from(i16::MIN), f64::from(i16::MAX))
                            as i16
                    } else {
                        0
                    },
                    designator: self.top_designator(band),
                }
            }),
            helicopters_per_day: self.helicopters as f32,
        }
    }
}
