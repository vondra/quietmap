//! Builds one manifest's inputs into the popup and painter's files.
//! `qm-build COMMAND --year years/YEAR.json --sources ROOT --out OUTPUT`.
//! `year` runs the chain; spatial steps take `--squares X:Y,X:Y` (or `all`, or `@FILE`).
//! `add-ranges --base YEAR_ROOT` adds the military fields to a year's sources written without them.
//! The source inventory and flow dates live only in the
//! manifest. Completion verifies the required model inputs and binds the output to its manifest.

mod aircraft;
mod airport;
mod arrow_io;
mod barriers;
mod boxes;
mod cli;
mod climate;
mod codes;
mod commands;
mod commands_aircraft;
mod commands_aircraft_check;
mod commands_airspace;
mod dev4;
mod facilities;
mod geodesy;
mod geometry;
mod inputs;
mod obstacles;
mod osm;
mod osm_auxiliary;
mod period;
mod pipeline;
mod pipeline_files;
mod pipeline_plan;
mod pipeline_storage;
#[cfg(test)]
mod pipeline_tests;
mod railways;
mod rasters;
mod rings;
mod roads;
mod screening;
mod ship_occupancy;
mod source_outlines;
mod source_tables;
mod sources;
mod stage1;
mod structures;
mod terrain;
mod terrain_completion;
mod terrain_fine;
mod traffic;
mod weather;
mod year;
mod year_models;

#[cfg(test)]
pub(crate) use cli::parse_squares;

/// Arithmetic median of `values` sorted in place; `None` when empty.
pub(crate) fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        0.5 * (values[mid - 1] + values[mid])
    } else {
        values[mid]
    })
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = commands::run(&arguments) {
        eprintln!("qm-build: {error}");
        std::process::exit(1);
    }
}
