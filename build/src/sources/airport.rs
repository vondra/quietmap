//! Airport ground operations as sources of the aircraft layer: every aeroway line with taxiing or
//! vehicles ([`crate::airport`]) a line piece above the pavement carrying its sound power per metre,
//! and one contributor per airport, as dev4 showed them.

use super::{Converted, fields, group_key, split_at_tile_edges};
use crate::airport::file::{self, LineTraffic};
use crate::airport::lines::Aeroway;
use crate::dev4::Square;
use serde_json::json;
use std::path::Path;
use tiles::geo::{GlobalSteps, Mercator};
use tiles::sources::{Attribute, Layer};

/// dev4's ground-operations source height (`GROUND_OPS_SOURCE_HEIGHT_M`).
const SOURCE_HEIGHT_M: f64 = 4.0;
/// The platform is half the pavement: runways 45 m and taxiways 23 m wide (ICAO Annex 14, code E).
const RUNWAY_HALF_WIDTH_M: f64 = 22.5;
const TAXIWAY_HALF_WIDTH_M: f64 = 11.5;
/// The sources format holds levels above -100 dB: a band this quiet is silence.
const QUIETEST_STORED_DB: f64 = -99.0;

/// The attribute of a line with traffic: 4 m above the pavement (hard ground under the source, as a
/// road's), grouped and named by its airport.
pub fn attribute(line: &LineTraffic) -> Attribute {
    let key = &line.airport.key;
    let [arrivals, departures, vehicles] = line
        .movements_per_day
        .map(|count| (count * 10.0).round() / 10.0);
    Attribute {
        layer: Layer::Aircraft,
        height_m: SOURCE_HEIGHT_M,
        ground_percent: 0,
        platform_half_width_m: match line.aeroway {
            Aeroway::Runway | Aeroway::Stopway => RUNWAY_HALF_WIDTH_M,
            Aeroway::Taxiway => TAXIWAY_HALF_WIDTH_M,
        },
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: group_key(&["airport", key]),
        emission: line.power_db.map(|bands| {
            bands.map(|level| {
                if level < QUIETEST_STORED_DB {
                    f64::NEG_INFINITY
                } else {
                    level
                }
            })
        }),
        display: fields(json!([
            format!("{key} ground operations"),
            format!("airport_traffic:{key}"),
            line.airport.name,
            arrivals,
            departures,
            vehicles,
        ])),
    }
}

/// Converts the aeroway lines with traffic of one square (the traffic pass's file under
/// `traffic`); returns how many lines emit.
pub fn convert(traffic: &Path, square: Square, out: &mut Vec<Converted>) -> Result<usize, String> {
    let lines = file::read(traffic, square)?;
    for line in &lines {
        let attribute = attribute(line);
        let [start, end] = line
            .ends
            .map(|[lat, lon]| GlobalSteps::nearest(Mercator::from_degrees(lat, lon)));
        for part in split_at_tile_edges(start, end) {
            out.push(Converted {
                tile: part.tile,
                ends: part.ends,
                attribute: attribute.clone(),
                deck_m: None,
            });
        }
    }
    Ok(lines.len())
}

#[cfg(test)]
#[path = "airport_tests.rs"]
mod tests;
