//! The TEN-T rail network carrying freight (the GISCO layer of Regulation 1315/2013's maps, EU27,
//! `fetch/tent.sh`): a heavy rail row whose middle lies within [`MATCH_M`] of a TEN-T freight line
//! of its own country and runs within [`MATCH_ANGLE_DEG`] of it takes that line's tier, the highest
//! of the lines it matches. The rail converter weighs a country's guessed freight by the tiers; a
//! country the maps do not cover has no tiers, and at a border a row ignores the neighbour's lines.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// A row matches a line within this distance (m on the ground) and angle.
const MATCH_M: f64 = 100.0;
const MATCH_ANGLE_DEG: f64 = 30.0;
/// Index cells (Web Mercator m); a segment is listed in the cells its box meets and their
/// neighbours, so a row's middle finds every segment within reach in its own cell.
const CELL_M: f64 = 2_000.0;

/// Where a row runs: off the network, on a TEN-T freight line, on a core network corridor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Off = 0,
    Network = 1,
    Corridor = 2,
}

/// The network's segments (Web Mercator m) with their tiers and member states (ISO 3166 alpha-2),
/// indexed by cell.
#[derive(Default)]
pub struct FreightNetwork {
    segments: Vec<([f64; 4], Tier, [u8; 2])>,
    cells: HashMap<(i64, i64), Vec<u32>>,
    countries: BTreeSet<[u8; 2]>,
}

fn cell(value: f64) -> i64 {
    (value / CELL_M).floor() as i64
}

impl FreightNetwork {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Self::parse(&text).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// One line string per line: its tier (1 network, 2 corridor), its member state and its
    /// vertices `x y ...`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut network = FreightNetwork::default();
        for (number, line) in text.lines().enumerate() {
            let invalid = || format!("line {}: not a tier, a country and a line", number + 1);
            let mut fields = line.split_whitespace();
            let tier = match fields.next() {
                Some("1") => Tier::Network,
                Some("2") => Tier::Corridor,
                _ => return Err(invalid()),
            };
            let country = crate::source_tables::country_code(fields.next().unwrap_or_default())
                .map_err(|_| invalid())?;
            let vertices = fields
                .map(|value| value.parse::<f64>())
                .collect::<Result<Vec<f64>, _>>()
                .map_err(|_| invalid())?;
            if vertices.len() < 4 || vertices.len() % 2 != 0 {
                return Err(invalid());
            }
            for pair in vertices.windows(4).step_by(2) {
                network.add([pair[0], pair[1], pair[2], pair[3]], tier, country);
            }
        }
        Ok(network)
    }

    /// Whether the maps cover `country`, so that its rows have tiers.
    pub fn covers(&self, country: [u8; 2]) -> bool {
        self.countries.contains(&country)
    }

    fn add(&mut self, [x0, y0, x1, y1]: [f64; 4], tier: Tier, country: [u8; 2]) {
        self.countries.insert(country);
        let index = self.segments.len() as u32;
        self.segments.push(([x0, y0, x1, y1], tier, country));
        for cx in cell(x0.min(x1)) - 1..=cell(x0.max(x1)) + 1 {
            for cy in cell(y0.min(y1)) - 1..=cell(y0.max(y1)) + 1 {
                self.cells.entry((cx, cy)).or_default().push(index);
            }
        }
    }

    /// The tier of a row of `country` from `a` to `b` (Web Mercator m).
    pub fn tier(&self, country: [u8; 2], a: [f64; 2], b: [f64; 2]) -> Tier {
        let middle = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        let latitude = crate::geodesy::mercator_y_to_lat_rad(middle[1]);
        let ground = latitude.cos();
        let direction = (b[1] - a[1]).atan2(b[0] - a[0]);
        let mut best = Tier::Off;
        let Some(listed) = self.cells.get(&(cell(middle[0]), cell(middle[1]))) else {
            return best;
        };
        for &index in listed {
            let ([x0, y0, x1, y1], tier, line_country) = self.segments[index as usize];
            if tier <= best || line_country != country {
                continue;
            }
            let (dx, dy) = (x1 - x0, y1 - y0);
            let distance = crate::geodesy::point_to_segment_2d(middle, [x0, y0], [x1, y1]) * ground;
            let pi = std::f64::consts::PI;
            let angle = ((dy.atan2(dx) - direction + pi / 2.0).rem_euclid(pi) - pi / 2.0).abs();
            if distance <= MATCH_M && angle <= MATCH_ANGLE_DEG.to_radians() {
                best = tier;
            }
        }
        best
    }
}

#[cfg(test)]
#[path = "tent_tests.rs"]
mod tests;
