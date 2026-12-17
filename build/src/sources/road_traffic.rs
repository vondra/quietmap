//! The daily traffic of the road rows nobody counted, from the buildings ([`crate::traffic`]): a
//! local street carries the trip ends routed down it to the nearest main road, and in a town an
//! unclassified street, or a residential street that a bus line runs along or a two-way one that is
//! a shortcut between main roads, at least what its trip ends around predict for an unclassified
//! street; a secondary, tertiary or unclassified road takes the counted roads'
//! relation between their traffic and the trip ends generated around them, and a motorway, trunk,
//! primary road or link that of the major-road model, in the countries whose counts it predicts
//! better than their class constants (the year run's building-road-models table,
//! [`super::road_model_fit`]). Class estimates are replaced, a country's own defaults stay, and a
//! count copied from a main road (`road_copies`) takes the model in every country. Squares whose
//! buildings are not mapped keep dev4's guesses, and a copy carries none.

use crate::dev4::{Square, Table, column};
use crate::source_tables::{BusModel, MainModel, RoadModels};
use crate::traffic::{SquareTraffic, Surroundings};
use arrow_array::{Float32Array, UInt8Array};
use std::path::Path;

const MAPPED_TRIP_ENDS_PER_KM: f64 = 30.0;
/// Trip ends added before the major-road model takes their logarithm, so a road among none has a
/// finite expectation (the 2026 fit's choice, kept for both years).
pub(crate) const MAJOR_TRIP_END_OFFSET: f64 = 100.0;

fn by_built_up([rural, urban]: [f64; 2], built_up: u8) -> f64 {
    match built_up {
        1 => rural,
        URBAN => urban,
        _ => 0.5 * (rural + urban),
    }
}

/// Whether the major-road model replaces a major row's guess: a class prior where the model beat
/// the priors, never a fallback's total, a copy and a count or estimate the road cannot carry
/// (`road_counts`) everywhere (a main road's count is no estimate of its ramp's).
fn major_model_replaces(models: &RoadModels, guess: Guess, iso: [u8; 2]) -> bool {
    match guess {
        Guess::ClassPrior => models.major_countries.contains(&iso),
        Guess::Fallback => false,
        Guess::Copy | Guess::Implausible => true,
    }
}

/// The major-road model's group of a class: motorway, trunk, primary, any link.
pub(crate) fn major_group(class: u8) -> Option<usize> {
    match class {
        0 => Some(0),
        1 => Some(1),
        2 => Some(2),
        10..=12 => Some(3),
        _ => None,
    }
}

/// A main-class model's daily traffic among `around` trip ends (capped at the counted rows' bound),
/// `None` among none.
pub(crate) fn main_prediction(
    model: &MainModel,
    around: f64,
    (built_up, oneway): (u8, bool),
) -> Option<f64> {
    let around = around.min(model.most_around);
    (around > 0.0).then(|| {
        (by_built_up(model.intercept, built_up)
            + model.slope * around.ln()
            + if oneway { model.oneway } else { 0.0 })
        .exp()
    })
}

/// The major-road model's daily traffic of a row of `group` among the trip ends `around` its
/// radii (`models.major_radii_m`).
pub(crate) fn major_group_prediction(
    models: &RoadModels,
    group: usize,
    around: [f64; 3],
    (built_up, oneway, lanes): (u8, bool, u8),
) -> f64 {
    let model = &models.major[group];
    let density: f64 = around
        .iter()
        .zip(model.slopes)
        .map(|(&trip_ends, slope)| slope * (trip_ends + MAJOR_TRIP_END_OFFSET).ln())
        .sum();
    let lanes_term = if lanes > 0 {
        models.major_ln_lanes * f64::from(lanes).ln()
    } else {
        models.major_lanes_unknown
    };
    let oneway_term = if oneway { models.major_oneway } else { 0.0 };
    (by_built_up(model.intercept, built_up) + density + lanes_term + oneway_term).exp()
}

pub fn thai_rural_road_ref(reference: &str) -> bool {
    reference.split(';').any(|part| {
        let Some((province, number)) = part.trim().split_once('.') else {
            return false;
        };
        let letters = province.chars().count();
        let number = number.trim();
        (1..=2).contains(&letters)
            && province
                .chars()
                .all(|c| ('\u{0E01}'..='\u{0E2E}').contains(&c))
            && number.len() == 4
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

const TREE_CLASSES: [u8; 3] = [5, 6, 7];
const RESIDENTIAL: u8 = 5;
const UNCLASSIFIED: u8 = 9;
const URBAN: u8 = 2;

/// What a guessed row's own traffic is: dev4's class prior (no dataset), a country default or
/// classification fallback, whose totals stand on a main road, a main road's count copied onto
/// it (`road_copies`), none of its own, or a count or estimate that is not the road's
/// (`road_counts`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Guess {
    ClassPrior,
    Fallback,
    Copy,
    Implausible,
}

pub struct BuildingTraffic {
    traffic: SquareTraffic,
    surroundings: Surroundings,
}

impl BuildingTraffic {
    /// The traffic of the rows of `square`'s road table `roads` (the traffic file's rows must be
    /// its rows), `None` where the square has no traffic file or its buildings are not mapped.
    pub fn load(dir: &Path, square: Square, roads: &Table) -> Result<Option<Self>, String> {
        let Some(traffic) = crate::traffic::read(dir, square)? else {
            return Ok(None);
        };
        let mut rows = 0;
        let mut local_m = 0.0;
        for batch in &roads.batches {
            let class = column::<UInt8Array>(batch, "road_class")?;
            let length = column::<Float32Array>(batch, "length_m")?;
            rows += batch.num_rows();
            local_m += (0..batch.num_rows())
                .filter(|&row| {
                    TREE_CLASSES.contains(&class.value(row)) || class.value(row) == UNCLASSIFIED
                })
                .map(|row| f64::from(length.value(row)))
                .sum::<f64>();
        }
        if traffic.flows.len() != rows {
            return Err(format!(
                "square {}:{}: {} rows of traffic for {rows} road rows",
                square.x,
                square.y,
                traffic.flows.len()
            ));
        }
        let generated: f64 = traffic.grid.iter().map(|&v| f64::from(v)).sum();
        let local_km = local_m / 1_000.0;
        if local_km > 0.0 && generated / local_km < MAPPED_TRIP_ENDS_PER_KM {
            return Ok(None);
        }
        Ok(Some(BuildingTraffic {
            traffic,
            surroundings: Surroundings::load(dir, square)?,
        }))
    }

    /// The trip ends within `radius_m` of the z30 point `middle`.
    pub fn around(&self, middle: (i32, i32), radius_m: f64) -> f64 {
        self.surroundings.around(middle, radius_m)
    }

    /// The world major-road model's daily traffic of a row: a motorway, trunk, primary road or
    /// link by its group, any other class as a primary road.
    pub fn major_prediction(
        &self,
        models: &RoadModels,
        middle: (i32, i32),
        (class, built_up, oneway, lanes): (u8, u8, bool, u8),
    ) -> f64 {
        let around = models
            .major_radii_m
            .map(|radius| self.surroundings.around(middle, radius));
        major_group_prediction(
            models,
            major_group(class).unwrap_or(2),
            around,
            (built_up, oneway, lanes),
        )
    }

    /// The modelled daily total of a row whose traffic dev4 guessed or whose count is a copy,
    /// `None` where no model replaces it (the conversion keeps a guess and drops a copy): `class`
    /// (dev4 code), `built_up` (0 unknown, 1 rural, 2 urban), `bus_line` (its way carries a bus,
    /// trolleybus or coach line), `middle` (z30). A fallback's total stands on a main road (its
    /// split does not); a copy takes the model of its class wherever there is one.
    pub fn total(
        &self,
        models: &RoadModels,
        row: usize,
        (class, built_up, oneway, bus_line): (u8, u8, bool, bool),
        (middle, country_iso, guess): ((i32, i32), u16, Guess),
        (thai_rural_road, lanes): (bool, u8),
    ) -> Option<f64> {
        let flow = self
            .traffic
            .flows
            .get(row)
            .copied()
            .filter(|f| f.is_finite());
        // A residential street in a town that a bus line runs along, or a two-way one that is a
        // shortcut between main roads ([`crate::traffic`]), collects what passes through as the
        // town's unclassified streets do: on Great Britain's random sample of counted minor roads its
        // shortcut streets carry 907 vehicles a day, its other residential streets 372-469, at
        // routed trips of about 120 (the About page "Data preparation", road observations).
        // It takes a two-way street's traffic: the counted local streets are all two-way, and the
        // other classes' one-way roads carry 0.83-0.93 of their two-way ones, where the unclassified
        // fit's one-way term (1.5 times in 2026, 2.2 in 2024) put 4,200 vehicles a day on Barcelona's
        // one-way back streets with a bus line. A one-way street without a line keeps its routed
        // trips: the sample's 93 one-way residential streets are too few to stand for their class.
        let shortcut = self.traffic.shortcut.get(row).copied().unwrap_or(false);
        let (class, oneway) =
            if class == RESIDENTIAL && built_up == URBAN && (bus_line || (shortcut && !oneway)) {
                (UNCLASSIFIED, false)
            } else {
                (class, oneway)
            };
        let iso = country_iso.to_le_bytes();
        let main = |model: &MainModel| {
            main_prediction(
                model,
                self.around(middle, model.radius_m),
                (built_up, oneway),
            )
        };
        if major_group(class).is_some() {
            if !major_model_replaces(models, guess, iso) {
                return None;
            }
            return Some(self.major_prediction(models, middle, (class, built_up, oneway, lanes)));
        }
        let regional = models.regional_main.iter().find(|row| row.country == iso);
        let regional = regional.filter(|_| thai_rural_road);
        let model = regional
            .and_then(|row| row.models.iter().find(|model| model.class == class))
            .or_else(|| models.main.iter().find(|model| model.class == class));
        match (class, flow, model) {
            (c, Some(flow), _) if TREE_CLASSES.contains(&c) => Some(f64::from(flow)),
            // In a town an unclassified street also collects what passes through; outside one it
            // is a village's lane (one by a village hotel carries its 33 cars a day, where the fit
            // on British and French minor roads put 301).
            (UNCLASSIFIED, flow, Some(model)) => {
                let routed = flow.map_or(0.0, f64::from);
                if built_up == URBAN {
                    Some(main(model).map_or(routed, |related| related.max(routed)))
                } else {
                    Some(routed)
                }
            }
            (_, _, Some(model)) if guess != Guess::Fallback => main(model),
            _ => None,
        }
    }
}

impl BuildingTraffic {
    /// The share of [`super::bus`]'s buses a street's lines run at `middle` (z30).
    pub fn bus_service(&self, model: &BusModel, middle: (i32, i32)) -> f64 {
        bus_service_share(model, self.bus_trip_ends(middle))
    }

    /// The trip ends within 2 km of `middle` (z30) that set a street's bus service.
    pub fn bus_trip_ends(&self, middle: (i32, i32)) -> f64 {
        self.surroundings.around(middle, 2_000.0)
    }
}

pub(crate) fn bus_service_share(model: &BusModel, trip_ends: f64) -> f64 {
    (trip_ends.min(model.most_trip_ends) / model.city_trip_ends)
        .powf(model.service_exponent)
        .max(model.least_service)
}

#[cfg(test)]
#[path = "road_traffic_tests.rs"]
mod tests;
