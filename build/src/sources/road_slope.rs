//! Road slopes from the bare earth, for the CNOSSOS-EU gradient correction (2.2.4): each row's
//! slope along its way over [`WINDOW_HALF_M`] either side of its middle, the heights read from the
//! square's one-arc-second terrain at the window's ends (a shorter window reads the lattice's 31 m
//! steps as slopes). A bridge or a tunnel is not on the terrain (under a deck is the valley, over a
//! tunnel the hill): the road runs straight between the ground at its two ends, and its own rows
//! read level.

use super::metres;
use crate::dev4::{Dev4, Square, z9_raster_window};
use std::collections::HashMap;
use tiles::terrain::{HEIGHT_MISSING, NODES_PER_DEGREE, Window, height_m_of_code};

/// Half the window a row's slope is taken over (m).
pub const WINDOW_HALF_M: f64 = 50.0;
/// Ways whose window is shorter than this read level (m).
pub const WINDOW_MIN_M: f64 = 20.0;
/// Consecutive rows of a way join when their ends are this close (degrees, about 1 m).
const JOIN_DEGREES: f64 = 1e-5;

/// A square's bare-earth heights (empty over the ocean).
pub struct SquareHeights {
    window: Window,
    dem: Vec<u8>,
}

impl SquareHeights {
    pub fn load(dev4: &Dev4, square: Square) -> Result<Self, String> {
        let window = z9_raster_window(square);
        let path = dev4.raster_file(square, "dem.u16le");
        let dem = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        if !dem.is_empty() && dem.len() != 2 * window.node_count() {
            return Err(format!(
                "{}: {} bytes for {window:?}",
                path.display(),
                dem.len()
            ));
        }
        Ok(SquareHeights { window, dem })
    }

    fn node(&self, row: i64, column: i64) -> Option<f64> {
        let (rows, columns) = (i64::from(self.window.rows), i64::from(self.window.columns));
        let (row, column) = (row.clamp(0, rows - 1), column.clamp(0, columns - 1));
        let at = 2 * (row * columns + column) as usize;
        let code = u16::from_le_bytes([self.dem[at], self.dem[at + 1]]);
        (code != HEIGHT_MISSING).then(|| height_m_of_code(code))
    }

    /// The bilinear height (m) at a place, the window's edge nodes standing for places beyond it;
    /// `None` over the ocean or a hole.
    pub fn at(&self, lat: f64, lon: f64) -> Option<f64> {
        if self.dem.is_empty() {
            return None;
        }
        let nodes = f64::from(NODES_PER_DEGREE);
        let row = f64::from(self.window.north_node) - lat * nodes;
        let column = lon * nodes - f64::from(self.window.west_node);
        let (r, c) = (row.floor(), column.floor());
        let (fr, fc) = (row - r, column - c);
        let (r, c) = (r as i64, c as i64);
        let [a, b, d, e] = [
            self.node(r, c)?,
            self.node(r, c + 1)?,
            self.node(r + 1, c)?,
            self.node(r + 1, c + 1)?,
        ];
        Some((a * (1.0 - fc) + b * fc) * (1.0 - fr) + (d * (1.0 - fc) + e * fc) * fr)
    }
}

/// One row of a way: its order on the way, its ends (latitude, longitude) and whether it is a
/// bridge or a tunnel.
#[derive(Debug, Clone, Copy)]
pub struct WayRow {
    pub row: usize,
    pub segment_index: i16,
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub off_ground: bool,
}

/// The place `along_m` metres along a chain of `places` with cumulative `distances`.
fn place_along(places: &[(f64, f64)], distances: &[f64], along_m: f64) -> (f64, f64) {
    let k = distances
        .partition_point(|&d| d <= along_m)
        .clamp(1, places.len() - 1);
    let span = distances[k] - distances[k - 1];
    let t = if span > 0.0 {
        (along_m - distances[k - 1]) / span
    } else {
        0.0
    };
    let (a, b) = (places[k - 1], places[k]);
    (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
}

/// A chain of a way's rows that join end to start: its rows, the places along it (its start, then
/// every row's end) and the distance to each from its start (m).
pub struct Chain<'w> {
    pub rows: &'w [WayRow],
    pub places: Vec<(f64, f64)>,
    pub distances: Vec<f64>,
}

impl Chain<'_> {
    pub fn total(&self) -> f64 {
        self.distances[self.distances.len() - 1]
    }
}

/// The chains of every way, its rows put in their order on it first.
pub fn chains(ways: &mut HashMap<i64, Vec<WayRow>>) -> Vec<Chain<'_>> {
    let mut chains = Vec::new();
    for way in ways.values_mut() {
        way.sort_by_key(|row| row.segment_index);
        let way: &[WayRow] = way;
        let mut first = 0;
        while first < way.len() {
            let mut last = first;
            while last + 1 < way.len() {
                let (a, b) = (way[last].end, way[last + 1].start);
                if (a.0 - b.0).abs() > JOIN_DEGREES || (a.1 - b.1).abs() > JOIN_DEGREES {
                    break;
                }
                last += 1;
            }
            let rows = &way[first..=last];
            let places: Vec<(f64, f64)> = std::iter::once(rows[0].start)
                .chain(rows.iter().map(|row| row.end))
                .collect();
            let mut distances = vec![0.0];
            for pair in places.windows(2) {
                distances.push(distances[distances.len() - 1] + metres(pair[0], pair[1]));
            }
            chains.push(Chain {
                rows,
                places,
                distances,
            });
            first = last + 1;
        }
    }
    chains
}

/// Every row's slope (%, positive when climbing from its start to its end; 0 on bridges, tunnels,
/// short ways and where the terrain is missing), from the chains of each way.
pub fn row_slopes(chains: &[Chain], heights: &SquareHeights, rows: usize) -> Vec<f64> {
    let mut slopes = vec![0.0; rows];
    for chain in chains {
        let (places, distances, total) = (&chain.places, &chain.distances, chain.total());
        // The spans of the chain off the ground (bridges and tunnels), from and to (m).
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for (k, row) in chain.rows.iter().enumerate() {
            if !row.off_ground {
                continue;
            }
            match spans.last_mut() {
                Some(span) if span.1 == distances[k] => span.1 = distances[k + 1],
                _ => spans.push((distances[k], distances[k + 1])),
            }
        }
        let ground = |along: f64| {
            let (lat, lon) = place_along(places, distances, along);
            heights.at(lat, lon)
        };
        // The road's height: the terrain, or across a span (its ends included: where the chain
        // ends off the ground, the ground there is under the deck or over the tunnel) the line
        // between the ground at its ends (one end alone where the chain starts or ends off the
        // ground).
        let height = |along: f64| match spans.iter().find(|span| span.0 <= along && along <= span.1)
        {
            None => ground(along),
            Some(&(from, to)) => {
                let ends = [
                    (from > 0.0).then(|| ground(from)).flatten(),
                    (to < total).then(|| ground(to)).flatten(),
                ];
                match ends {
                    [Some(a), Some(b)] if to > from => {
                        Some(a + (b - a) * (along - from) / (to - from))
                    }
                    [Some(a), _] => Some(a),
                    [None, Some(b)] => Some(b),
                    [None, None] => None,
                }
            }
        };
        for (k, row) in chain.rows.iter().enumerate() {
            if row.off_ground {
                continue;
            }
            let middle = 0.5 * (distances[k] + distances[k + 1]);
            let (from, to) = (
                (middle - WINDOW_HALF_M).max(0.0),
                (middle + WINDOW_HALF_M).min(total),
            );
            if to - from < WINDOW_MIN_M {
                continue;
            }
            if let (Some(low), Some(high)) = (height(from), height(to)) {
                slopes[row.row] = 100.0 * (high - low) / (to - from);
            }
        }
    }
    slopes
}

#[cfg(test)]
#[path = "road_slope_tests.rs"]
mod tests;
