//! The timetabled buses along a road row: the shapes passing within 15 m of its midpoint within
//! 30 degrees of its bearing (a one-way row only in its direction), each shape's trips once.

use super::bus_timetables::Shape;
use std::collections::HashMap;

/// A shape runs along a row whose midpoint lies this close to one of its segments (the 2026 fit's
/// `measure.py`: about a lane and a half each side of a mapped centre line).
const MOST_DISTANCE_M: f64 = 15.0;
/// ...and whose segment there turns at most this far from the row's bearing.
const MOST_TURN_DEG: f64 = 30.0;
/// Segments are indexed in square cells of this side.
const CELL_M: f64 = 40.0;

/// Local metres east and north of a place's centre (`measure.py`'s equirectangular frame).
#[derive(Clone, Copy)]
pub(super) struct LocalFrame {
    centre: [f64; 2],
    metres_per_degree: [f64; 2],
}

impl LocalFrame {
    /// The frame of bounds `[south, west, north, east]`.
    pub fn new([south, west, north, east]: [f64; 4]) -> Self {
        let centre = [0.5 * (south + north), 0.5 * (west + east)];
        LocalFrame {
            centre,
            metres_per_degree: [110_540.0, 111_320.0 * centre[0].to_radians().cos()],
        }
    }

    /// (east, north) metres of a (latitude, longitude).
    pub fn metres(&self, [lat, lon]: [f64; 2]) -> [f64; 2] {
        [
            (lon - self.centre[1]) * self.metres_per_degree[1],
            (lat - self.centre[0]) * self.metres_per_degree[0],
        ]
    }
}

/// The segments of a place's shapes in a grid of [`CELL_M`] cells.
pub(super) struct ShapeIndex<'a> {
    frame: LocalFrame,
    shapes: Vec<&'a Shape>,
    segments: Vec<([f64; 2], [f64; 2], usize)>,
    cells: HashMap<[i64; 2], Vec<usize>>,
}

fn cell_of(metres: f64) -> i64 {
    (metres / CELL_M).floor() as i64
}

impl<'a> ShapeIndex<'a> {
    /// The segments of `shapes` that reach within [`MOST_DISTANCE_M`] of the bounds.
    pub fn new(bounds: [f64; 4], shapes: Vec<&'a Shape>) -> Self {
        let frame = LocalFrame::new(bounds);
        let [west_south, east_north] = [
            frame.metres([bounds[0], bounds[1]]),
            frame.metres([bounds[2], bounds[3]]),
        ];
        let mut index = ShapeIndex {
            frame,
            shapes,
            segments: Vec::new(),
            cells: HashMap::new(),
        };
        for (shape, points) in index.shapes.iter().map(|shape| &shape.points).enumerate() {
            let metres: Vec<[f64; 2]> = points.iter().map(|&point| frame.metres(point)).collect();
            for pair in metres.windows(2) {
                let [a, b] = [pair[0], pair[1]];
                if a == b {
                    continue;
                }
                let low = [
                    a[0].min(b[0]) - MOST_DISTANCE_M,
                    a[1].min(b[1]) - MOST_DISTANCE_M,
                ];
                let high = [
                    a[0].max(b[0]) + MOST_DISTANCE_M,
                    a[1].max(b[1]) + MOST_DISTANCE_M,
                ];
                if high[0] < west_south[0]
                    || low[0] > east_north[0]
                    || high[1] < west_south[1]
                    || low[1] > east_north[1]
                {
                    continue;
                }
                let segment = index.segments.len();
                index.segments.push((a, b, shape));
                for x in cell_of(low[0])..=cell_of(high[0]) {
                    for y in cell_of(low[1])..=cell_of(high[1]) {
                        index.cells.entry([x, y]).or_default().push(segment);
                    }
                }
            }
        }
        index
    }

    /// The timetable's buses a day along the row from `start` to `end` (latitude, longitude):
    /// the trips of every shape running along it, once a shape, over seven days. `oneway` is the
    /// prepared code: 0 two-way, 2 one-way against the row's drawn direction, 1, 3 (a roundabout)
    /// and 4 (a motorway) one-way along it. `None` for a row too short (under a metre) to have a
    /// bearing.
    pub fn buses_along(&self, start: [f64; 2], end: [f64; 2], oneway: u8) -> Option<f64> {
        let [a, b] = [self.frame.metres(start), self.frame.metres(end)];
        let along = [b[0] - a[0], b[1] - a[1]];
        let length = along[0].hypot(along[1]);
        if length < 1.0 {
            return None;
        }
        let sign = if oneway == 2 { -1.0 } else { 1.0 };
        let unit = [sign * along[0] / length, sign * along[1] / length];
        let middle = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        let least_cosine = MOST_TURN_DEG.to_radians().cos();
        let mut matched: Vec<usize> = Vec::new();
        for &segment in self
            .cells
            .get(&[cell_of(middle[0]), cell_of(middle[1])])
            .into_iter()
            .flatten()
        {
            let (p, q, shape) = self.segments[segment];
            if matched.contains(&shape) {
                continue;
            }
            let run = [q[0] - p[0], q[1] - p[1]];
            let squared = run[0] * run[0] + run[1] * run[1];
            let t = (((middle[0] - p[0]) * run[0] + (middle[1] - p[1]) * run[1]) / squared)
                .clamp(0.0, 1.0);
            let nearest = [p[0] + t * run[0] - middle[0], p[1] + t * run[1] - middle[1]];
            if nearest[0].hypot(nearest[1]) > MOST_DISTANCE_M {
                continue;
            }
            let cosine = (run[0] * unit[0] + run[1] * unit[1]) / squared.sqrt();
            let along_the_row = if (1..=4).contains(&oneway) {
                cosine >= least_cosine
            } else {
                cosine.abs() >= least_cosine
            };
            if along_the_row {
                matched.push(shape);
            }
        }
        Some(
            matched
                .iter()
                .map(|&shape| self.shapes[shape].trips)
                .sum::<f64>()
                / 7.0,
        )
    }
}

#[cfg(test)]
#[path = "bus_shape_match_tests.rs"]
mod tests;
