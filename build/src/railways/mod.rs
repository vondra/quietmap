//! Match normalized rail movements to original topology, then finalize traffic and crossing approaches.
mod alignment;
mod claim_ends;
pub(crate) mod config;
mod corridor;
mod corridor_runs;
mod corridor_spans;
pub(crate) mod coverage;
mod cross_sections;
mod crossing_resolve;
mod crossings;
pub(crate) mod encode;
pub(crate) mod freight_eligibility;
mod horn_geometry;
mod horn_write;
mod horns;
mod leg_matcher;
mod local_match;
mod matcher;
pub(crate) mod merge;
mod model;
pub(crate) mod movements;
pub(crate) mod network;
mod parallel_geometry;
mod parallel_tracks;
pub(crate) mod prior_rules;
mod route;
mod search;
mod service;
mod source_routes;
mod split;
mod square_intervals;
mod station_pairs;
mod topology;
mod twin_tracks;
pub(crate) mod types;
mod write;
mod yards;

use crate::year::{Kind, YearInputs};
use std::path::Path;

pub fn build(
    inputs: &YearInputs,
    squares: &[crate::dev4::Square],
    output: &Path,
) -> Result<(), String> {
    if output.exists() {
        return Err("railways output must be a new directory".into());
    }
    if squares
        .iter()
        .any(|square| square.x >= 512 || square.y >= 512)
    {
        return Err("invalid railway square".into());
    }
    let model = model::RailModel::read(inputs.required(Kind::RailModel)?)?;
    let geography = inputs.required(Kind::OsmGeography)?;
    let flows = inputs.required(Kind::RailFlows)?;
    let selected = squares
        .iter()
        .map(|square| [square.x as u16, square.y as u16])
        .collect();
    let matched = matcher::read(
        &model,
        geography,
        flows,
        &inputs.manifest.flows.start,
        &inputs.manifest.flows.end,
        &selected,
    )?;
    let mut rows = matched.claims;
    let crossings = matched.crossings;
    let regions = if crossings.values().any(|list| !list.is_empty()) {
        Some(
            crate::osm::geography::Regions::read(inputs.required(Kind::PrepareRegions)?)
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let passenger_route_ways = source_routes::passenger_route_ways(geography)?;
    let mut squares = squares.to_vec();
    squares.sort_unstable();
    squares.dedup();
    for square in squares {
        let relative = format!("z9/{}/{}", square.x, square.y);
        let key = [square.x as u16, square.y as u16];
        let intervals = square_intervals::grouped(rows.remove(&key).unwrap_or_default());
        let own_crossings = crossings.get(&key).map(Vec::as_slice).unwrap_or_default();
        let rows = write::finalize_square(
            &model,
            &geography.join(&relative),
            own_crossings,
            regions.as_ref(),
            Some(horns::NeighborHorns {
                geography,
                all_crossings: &crossings,
            }),
            &intervals,
            &passenger_route_ways,
            &output.join(&relative),
            crate::osm::geometry::Square {
                x: square.x as u16,
                y: square.y as u16,
            },
        )?;
        if rows > 0 {
            eprintln!("railways: {relative}: {rows} finalized rows");
        }
    }
    Ok(())
}

#[cfg(test)]
mod conservation_tests;
#[cfg(test)]
mod cross_section_tests;
#[cfg(test)]
mod fixture_tests;

#[cfg(test)]
mod prior_tests;
#[cfg(test)]
mod registry_tests;
#[cfg(test)]
mod ruler_fixture;
