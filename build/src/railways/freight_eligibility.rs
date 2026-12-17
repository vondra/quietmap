//! Shared freight-eligibility rule for railway preparation, train-scale fitting and source emission.

use crate::dev4::z30_corner_mercator_m;
use arrow_array::{
    Array, BooleanArray, Int32Array, RecordBatch, StringArray, UInt8Array, UInt16Array,
};
use std::collections::HashMap;

/// A line run this fast or faster is built for high speed (the EU's category I, specially built
/// lines "equipped for speeds generally equal to or greater than 250 km/h", Directive 96/48/EC):
/// such lines carry passengers only unless mapped otherwise. dev4 gave its freight prior to every
/// line not mapped passenger-only: the Shinkansen took 10 freight trains a day a track, 6.67 of them
/// at night, on standard gauge no freight wagon of Japan's runs on.
pub(crate) const HIGH_SPEED_LINE_KMH: f64 = 250.0;

/// Per-row guessed-freight eligibility and high-speed line speed across a square's railway batches.
pub(crate) struct SquareFreightEligibility {
    pub takes_freight: Vec<bool>,
    pub line_speed: Vec<Option<f64>>,
}

/// Streams named high-speed pieces' posted speeds (weighted by Mercator chord length) into a
/// zero-allocation `(name, ref)` lookup table without buffering ordinary or unposted rows.
#[derive(Default)]
pub(crate) struct HighSpeedSpeedAccumulator {
    posted: HashMap<(String, String), Vec<(f64, f64)>>,
}

/// Posted km-weighted median speed of each named high-speed line in a square, borrowed by
/// `(name, ref)` without allocating lookup strings.
#[derive(Default)]
pub(crate) struct HighSpeedLineSpeeds {
    by_name: HashMap<String, Vec<(String, f64)>>,
}

impl HighSpeedSpeedAccumulator {
    pub(crate) fn push(
        &mut self,
        highspeed: bool,
        maxspeed: u16,
        name: &str,
        reference: &str,
        ends: [(i32, i32); 2],
    ) {
        if !highspeed || maxspeed == 0 || (name.is_empty() && reference.is_empty()) {
            return;
        }
        let [a, b] = ends.map(|(x, y)| z30_corner_mercator_m(x, y));
        self.posted
            .entry((name.to_owned(), reference.to_owned()))
            .or_default()
            .push((f64::from(maxspeed), (a[0] - b[0]).hypot(a[1] - b[1])));
    }

    pub(crate) fn finish(self) -> HighSpeedLineSpeeds {
        let mut by_name: HashMap<String, Vec<(String, f64)>> = HashMap::new();
        for ((name, reference), mut speeds) in self.posted {
            speeds.sort_by(|a, b| a.0.total_cmp(&b.0));
            let half = speeds.iter().map(|(_, length)| length).sum::<f64>() / 2.0;
            let mut length = 0.0;
            let median = speeds
                .iter()
                .find(|(_, row_length)| {
                    length += row_length;
                    length >= half
                })
                .map_or(speeds[0].0, |(speed, _)| *speed);
            by_name.entry(name).or_default().push((reference, median));
        }
        HighSpeedLineSpeeds { by_name }
    }
}

impl HighSpeedLineSpeeds {
    pub(crate) fn get(&self, name: &str, reference: &str) -> Option<f64> {
        self.by_name
            .get(name)?
            .iter()
            .find(|(r, _)| r == reference)
            .map(|(_, speed)| *speed)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

/// Read a UTF-8 Arrow cell, treating SQL nulls as empty strings.
pub(crate) fn utf8_value(array: &StringArray, row: usize) -> &str {
    if array.is_null(row) {
        ""
    } else {
        array.value(row)
    }
}

/// Whether a line built for `speed_kmh` and mapped with `traffic_mode` (`railway:traffic_mode`:
/// 0 unknown, 1 passenger, 2 freight, 3 mixed) takes guessed freight.
pub(crate) fn takes_guessed_freight(speed_kmh: f64, traffic_mode: u8) -> bool {
    match traffic_mode {
        1 => false,
        2 | 3 => true,
        _ => speed_kmh < HIGH_SPEED_LINE_KMH,
    }
}

/// Guessed-freight eligibility and high-speed line speed for one railway piece: `built_for` is the
/// higher of its posted speed and its named high-speed line's median speed (never the default).
pub(crate) fn row_takes_guessed_freight(
    highspeed: bool,
    maxspeed: u16,
    traffic_mode: u8,
    name: &str,
    reference: &str,
    line_speeds: &HighSpeedLineSpeeds,
) -> (bool, Option<f64>) {
    let line_speed =
        if highspeed && !line_speeds.is_empty() && (!name.is_empty() || !reference.is_empty()) {
            line_speeds.get(name, reference)
        } else {
            None
        };
    let built_for = line_speed.unwrap_or(0.0).max(f64::from(maxspeed));
    (takes_guessed_freight(built_for, traffic_mode), line_speed)
}

/// Compute guessed-freight eligibility and high-speed line speeds for every row of a square's
/// Arrow batches, in table order.
pub(crate) fn table_freight_eligibility(
    batches: &[RecordBatch],
) -> Result<SquareFreightEligibility, String> {
    let mut acc = HighSpeedSpeedAccumulator::default();
    for batch in batches {
        let start_gx = downcast::<Int32Array>(batch, "start_gx")?;
        let start_gy = downcast::<Int32Array>(batch, "start_gy")?;
        let end_gx = downcast::<Int32Array>(batch, "end_gx")?;
        let end_gy = downcast::<Int32Array>(batch, "end_gy")?;
        let maxspeed = downcast::<UInt16Array>(batch, "maxspeed")?;
        let highspeed = downcast::<BooleanArray>(batch, "highspeed")?;
        let names = downcast::<StringArray>(batch, "name")?;
        let refs = downcast::<StringArray>(batch, "ref")?;
        for row in 0..batch.num_rows() {
            acc.push(
                highspeed.value(row),
                maxspeed.value(row),
                utf8_value(names, row),
                utf8_value(refs, row),
                [
                    (start_gx.value(row), start_gy.value(row)),
                    (end_gx.value(row), end_gy.value(row)),
                ],
            );
        }
    }
    let line_speeds = acc.finish();
    let total_rows: usize = batches.iter().map(RecordBatch::num_rows).sum();
    let mut takes_freight = Vec::with_capacity(total_rows);
    let mut line_speed = Vec::with_capacity(total_rows);
    for batch in batches {
        let maxspeed = downcast::<UInt16Array>(batch, "maxspeed")?;
        let traffic_mode = downcast::<UInt8Array>(batch, "traffic_mode")?;
        let highspeed = downcast::<BooleanArray>(batch, "highspeed")?;
        let names = downcast::<StringArray>(batch, "name")?;
        let refs = downcast::<StringArray>(batch, "ref")?;
        for row in 0..batch.num_rows() {
            let (takes, speed) = row_takes_guessed_freight(
                highspeed.value(row),
                maxspeed.value(row),
                traffic_mode.value(row),
                utf8_value(names, row),
                utf8_value(refs, row),
                &line_speeds,
            );
            takes_freight.push(takes);
            line_speed.push(speed);
        }
    }
    Ok(SquareFreightEligibility {
        takes_freight,
        line_speed,
    })
}

use crate::arrow_io::column as downcast;

#[cfg(test)]
#[path = "freight_eligibility_tests.rs"]
mod tests;
