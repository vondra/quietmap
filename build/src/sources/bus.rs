//! Buses on uncounted roads: mapped route directions and tagged intervals, with the admitted
//! timetable fit applied to untagged service. A counted road keeps its count, buses included.

use crate::source_tables::BusModel;
use std::path::Path;

pub struct BusRoutes {
    ways: Vec<i64>,
    /// Line directions of the bus, trolleybus and coach lines without an interval, and the
    /// departures a day of the bus and trolleybus routes and of the coach routes with one.
    service: Vec<([u16; 3], [f32; 2])>,
}

impl BusRoutes {
    /// Reads `bus-ways.txt`: `way bus trolleybus coach bus_departures coach_departures` per line,
    /// sorted by way.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Self::parse(&text).map_err(|error| format!("{}: {error}", path.display()))
    }

    fn parse(text: &str) -> Result<Self, String> {
        let mut ways = Vec::new();
        let mut service = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let fields: Vec<&str> = line.split_ascii_whitespace().collect();
            let [way, bus, trolleybus, coach, departures, coach_departures] = fields[..] else {
                return Err(format!("line {}: expected six fields", number + 1));
            };
            let bad = |error: &dyn std::fmt::Display| format!("line {}: {error}", number + 1);
            let way: i64 = way.parse().map_err(|e| bad(&e))?;
            if ways.last().is_some_and(|&last| last >= way) {
                return Err(format!("line {}: ways not sorted", number + 1));
            }
            ways.push(way);
            service.push((
                [
                    bus.parse().map_err(|e| bad(&e))?,
                    trolleybus.parse().map_err(|e| bad(&e))?,
                    coach.parse().map_err(|e| bad(&e))?,
                ],
                [
                    departures.parse().map_err(|e| bad(&e))?,
                    coach_departures.parse().map_err(|e| bad(&e))?,
                ],
            ));
        }
        Ok(BusRoutes { ways, service })
    }

    /// Whether an OSM way carries a bus, trolleybus or coach line (every way listed carries one).
    pub fn serves(&self, way: i64) -> bool {
        self.lines(way).is_some()
    }

    /// An OSM way's bus, trolleybus and coach line directions without an interval and the
    /// departures a day of its bus and trolleybus and of its coach routes with one; `None` where
    /// no line runs.
    pub fn lines(&self, way: i64) -> Option<([u16; 3], [f32; 2])> {
        let index = self.ways.binary_search(&way).ok()?;
        Some(self.service[index])
    }

    /// Buses, the trolleybuses among them, and coaches a day on an OSM way, its lines without an
    /// interval running `service` of the buses where 100,000 trips a day begin or end within 2 km.
    /// The trolleybuses are the weight their line directions carry in the law; the departures of
    /// the routes with a tagged interval are buses (the list does not tell their mode).
    pub fn daily(&self, model: &BusModel, way: i64, service: f64) -> Daily {
        let Some(([bus, trolleybus, coach], [departures, coach_departures])) = self.lines(way)
        else {
            return Daily::default();
        };
        let trolleybus_directions = model.trolleybus_line_weight * f64::from(trolleybus);
        let line_directions = f64::from(bus) + trolleybus_directions;
        let lines = model.one_line_direction
            * line_directions.powf(model.line_directions_exponent)
            * service;
        Daily {
            buses: lines + f64::from(departures),
            trolleybuses: if line_directions > 0.0 {
                lines * trolleybus_directions / line_directions
            } else {
                0.0
            },
            coaches: f64::from(coach) * model.coach_departures + f64::from(coach_departures),
        }
    }
}

/// A way's scheduled vehicles a day ([`BusRoutes::daily`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Daily {
    /// City buses, trolleybuses among them.
    pub buses: f64,
    /// The buses that drive on overhead wires.
    pub trolleybuses: f64,
    pub coaches: f64,
}

#[cfg(test)]
#[path = "bus_tests.rs"]
mod tests;
