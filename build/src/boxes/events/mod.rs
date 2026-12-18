//! The aircraft events table: at a receiver every flight counts once, at its loudest moment (Doc 29
//! Eq. 4-8a, outdoors in the open); per band of that maximum level the flights of an average day by
//! the period of the moment, their mean height above the ground there and the type flying most of
//! them, and the helicopters of the lowest band. The weights are the boxes': a flight whose primary
//! segments pass a band counts on baseline days, one that passes it only through what the secondary
//! provider saw counts on increment days (the energy's P/B + S/I estimator, a count in place of the
//! energy).
//!
//! The builder ([`build_square`]) counts at every z16 cell of a square (`aircraft-events` tiles),
//! the checker at its points; both take every segment of a flight whose reach (its own LAmax
//! curve, the largest Delta_I) meets the receiver, so a louder power row along the track beats the
//! foot of the nearest segment as it does in the air.

mod counts;
mod moments;
mod receivers;

pub use counts::{EVENT_BANDS_DB, EventCounts, FlightPeaks, Peak};
pub(crate) use moments::horizontal_distance_m;
pub use receivers::{EVENTS_REACH_M, halo, squares_within_reach};

use super::read::FlightSegment;
use super::shuffle::{self, DayRoles};
use super::{emission_of, place_atmosphere};
use crate::dev4::Square;
use moments::{CellMoments, flight_moments};
use physics::doc29::atmosphere::PlaceAtmosphere;
use physics::weather::WeatherTable;
use rayon::prelude::*;
use receivers::{CELLS, Receivers};
use std::path::Path;
use tiles::aircraft_events::{CELLS_PER_SIDE, EventCell, encode};
use tiles::square::SquareWriter;

#[cfg(test)]
use moments::columns_within;
#[cfg(test)]
use receivers::{BLOCK, RECEIVER_HEIGHT_M};

/// A segment's identity in the shuffle: the same segment written to two squares' files (its
/// flight, ends, period and provider flags).
fn segment_key(segment: &FlightSegment) -> (u64, u8, u8, [u64; 6]) {
    let ends = [
        segment.start[0],
        segment.start[1],
        segment.start[2],
        segment.end[0],
        segment.end[1],
        segment.end[2],
    ];
    (
        segment.flight_id,
        segment.period,
        segment.flags,
        ends.map(f64::to_bits),
    )
}

/// Counts one day's flights at the square's cells: each flight once, its segments by
/// [`segment_key`] with the copies the squares' files share dropped, the flights in order and
/// each cell's flights added in that order.
fn count_day(
    counts: &mut [EventCounts],
    segments: &[FlightSegment],
    (receivers, place): (&Receivers, &PlaceAtmosphere),
    weights: (f64, f64),
) {
    let mut by_flight: Vec<(u64, u32)> = segments
        .iter()
        .enumerate()
        .map(|(index, segment)| (segment.flight_id, index as u32))
        .collect();
    by_flight.par_sort_unstable();
    let starts: Vec<usize> = (0..by_flight.len())
        .filter(|&index| index == 0 || by_flight[index - 1].0 != by_flight[index].0)
        .chain(std::iter::once(by_flight.len()))
        .collect();
    let flights: Vec<([u8; 4], bool, CellMoments)> = starts
        .par_windows(2)
        .map(|bounds| {
            let mut flight: Vec<&FlightSegment> = by_flight[bounds[0]..bounds[1]]
                .iter()
                .map(|&(_, index)| &segments[index as usize])
                .collect();
            flight.sort_by_key(|segment| segment_key(segment));
            flight.dedup_by_key(|segment| segment_key(segment));
            let first = flight[0];
            let helicopter =
                emission_of(first).is_some_and(|(aircraft, _)| aircraft.helicopter.is_some());
            (
                first.designator,
                helicopter,
                flight_moments(&flight, receivers, place),
            )
        })
        .collect();
    counts
        .par_chunks_mut(ROWS_PER_GROUP * CELLS)
        .enumerate()
        .for_each(|(group, cells)| {
            let first_cell = (group * ROWS_PER_GROUP * CELLS) as u32;
            for (designator, helicopter, moments) in &flights {
                let from = moments.partition_point(|(index, _)| *index < first_cell);
                for &(index, [primary, any]) in &moments[from..] {
                    let Some(cell) = cells.get_mut((index - first_cell) as usize) else {
                        break;
                    };
                    let mut peaks = FlightPeaks::new(*designator, *helicopter);
                    if let Some(peak) = primary {
                        peaks.add(peak, false);
                    }
                    if let Some(peak) = any {
                        peaks.add(peak, true);
                    }
                    cell.add(&peaks, weights);
                }
            }
        });
}

/// Rows of cells one thread adds a day's flights to.
const ROWS_PER_GROUP: usize = 8;

/// Builds the `aircraft-events` tiles of one z9 square from the day files of the squares within
/// [`EVENTS_REACH_M`] under `shuffled` (`days`: the window's, with their roles) and the terrain of
/// `terrain_root`; writes the tiles with a flight above the lowest band under `out`; returns the
/// number written. An increment day must also be a baseline day: the shuffle writes a day's
/// primary segments only on baseline days, and without them a flight the primary saw would count
/// again through its secondary segments.
pub fn build_square(
    (shuffled, days): (&Path, &[(String, DayRoles)]),
    (square, weather): (Square, &WeatherTable),
    terrain_root: &Path,
    out: &Path,
) -> Result<usize, String> {
    if let Some((day, _)) = days
        .iter()
        .find(|(_, roles)| roles.increment && !roles.baseline)
    {
        return Err(format!("aircraft events: {day} is an increment day only"));
    }
    let receivers = Receivers::new(square, terrain_root)?;
    let inputs = squares_within_reach(square);
    // Most of the world's squares have no flight within reach: none of their days is opened.
    let mut flown = false;
    for input in &inputs {
        flown |= shuffle::holds_days(shuffled, *input)?;
    }
    if !flown {
        return SquareWriter::create(out, tiles::Kind::AircraftEvents, square)?.finish();
    }
    let place = place_atmosphere(weather, square);
    let counts_pair = (
        days.iter().filter(|(_, roles)| roles.baseline).count(),
        days.iter().filter(|(_, roles)| roles.increment).count(),
    );
    // A day's segments of the squares within reach, read at once.
    let read_day = |day: &str| -> Result<Vec<FlightSegment>, String> {
        let read: Vec<Vec<FlightSegment>> = inputs
            .iter()
            .map(|input| shuffle::square_day(shuffled, *input, day))
            .collect::<Result<_, _>>()?;
        Ok(read.concat())
    };
    let mut counts = vec![EventCounts::default(); CELLS * CELLS];
    // The next day is read while this one is counted, on a thread of the square's own: a read
    // that waits for the disk holds none of the pool's threads.
    std::thread::scope(|scope| {
        let (sender, read) = std::sync::mpsc::sync_channel(0);
        scope.spawn(move || {
            for (day, _) in days {
                let segments = read_day(day);
                let failed = segments.is_err();
                if sender.send(segments).is_err() || failed {
                    break;
                }
            }
        });
        for ((_, roles), segments) in days.iter().zip(read) {
            let weights = roles.weights(counts_pair);
            count_day(&mut counts, &segments?, (&receivers, &place), weights);
        }
        Ok::<(), String>(())
    })?;
    let mut writer = SquareWriter::create(out, tiles::Kind::AircraftEvents, square)?;
    for tile_index in 0..64 {
        let (tile_column, tile_row) = (tile_index % 8, tile_index / 8);
        let cells: Vec<EventCell> = (0..CELLS_PER_SIDE * CELLS_PER_SIDE)
            .map(|cell| {
                let row = tile_row * CELLS_PER_SIDE + cell / CELLS_PER_SIDE;
                let column = tile_column * CELLS_PER_SIDE + cell % CELLS_PER_SIDE;
                counts[row * CELLS + column].cell()
            })
            .collect();
        if cells.iter().all(|cell| cell.bands[0].per_day == 0.0) {
            continue;
        }
        writer.add(square.tile(tile_index), &encode(&cells))?;
    }
    writer.finish()
}

#[cfg(test)]
mod tests;
