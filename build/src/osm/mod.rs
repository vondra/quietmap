//! Multi-pass OSM extraction, original transport topology and country joins from admitted inputs.

pub(crate) mod classify;
pub(crate) mod contracts;
mod finalize;
pub(crate) mod geography;
mod geography_output;
pub(crate) mod geometry;
pub(crate) mod ids;
pub(crate) mod junctions;
mod microsegment;
mod model_nodes;
pub(crate) mod node_cache;
mod output_paths;
mod pass2;
mod poi_join;
pub(crate) mod region_input;
mod relations;
mod speed_rules;
pub(crate) mod spill;
mod transport;
pub(crate) use transport::year_sibling_path;

use anyhow::{Result, anyhow, ensure};
use std::path::Path;

const SPILL_BUCKETS: usize = 32;

pub fn build(
    inputs: &crate::year::YearInputs,
    squares: &[crate::dev4::Square],
    output: &Path,
    scratch: &Path,
) -> Result<()> {
    let started = std::time::Instant::now();
    let cpu_before = process_cpu_seconds();
    let input = inputs
        .required(crate::year::Kind::PrepareOsm)
        .map_err(|error| anyhow!(error))?;
    let speeds =
        speed_rules::SpeedRules::read(inputs.osm_speed_table().map_err(|error| anyhow!(error))?)?;
    let regions = geography::Regions::read(
        inputs
            .required(crate::year::Kind::PrepareRegions)
            .map_err(|error| anyhow!(error))?,
    )?;
    output_paths::validate(output, scratch)?;
    ensure!(
        !squares.is_empty()
            && squares
                .iter()
                .all(|square| square.x < 512 && square.y < 512),
        "invalid or empty z9 selection"
    );
    let mut squares = squares.to_vec();
    squares.sort_unstable();
    squares.dedup();
    std::fs::create_dir(scratch)?;
    let cache_path = scratch.join("nodes");
    let spill_path = scratch.join("spill");
    eprintln!("osm: relation and junction census");
    let (manifest, junctions, needed) = relations::scan_relations_and_junctions(input)?;
    eprintln!("osm: selected node coordinates");
    let cache = node_cache::NodeCache::build(input, &cache_path, &needed)?;
    eprintln!("osm: {} selected node coordinates", cache.count());
    drop(needed);
    let mut spiller = spill::Spiller::new(&spill_path, SPILL_BUCKETS, speeds, &squares)?;
    let mut transport = transport::TransportSpill::new(&spill_path)?;
    eprintln!("osm: extraction and topology");
    let stats = pass2::extract_features(
        input,
        &cache,
        &manifest,
        &junctions,
        &mut spiller,
        &mut transport,
    )?;
    transport.finish()?;
    spiller.finish()?;
    drop(spiller);
    drop(cache);
    drop(junctions);
    std::fs::remove_file(cache_path)?;
    eprintln!(
        "osm: {} ways, {} features, {} relations, {} antimeridian rings omitted; finalizing",
        stats.ways_total,
        stats.features_total,
        stats.rels_assembled,
        stats.antimeridian_rings_omitted
    );
    std::fs::create_dir(output)?;
    finalize::finalize(&spill_path, output, SPILL_BUCKETS, &squares)?;
    geography::bake(&regions, &squares, output)?;
    std::fs::remove_dir_all(scratch)?;
    eprintln!(
        "osm: {} squares in {:.1} s ({:.1} CPU s)",
        squares.len(),
        started.elapsed().as_secs_f64(),
        process_cpu_seconds() - cpu_before
    );
    Ok(())
}

fn process_cpu_seconds() -> f64 {
    let read = |who: libc::c_int| {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: getrusage fills the rusage it is given for RUSAGE_SELF / RUSAGE_CHILDREN.
        let usage = unsafe {
            libc::getrusage(who, usage.as_mut_ptr());
            usage.assume_init()
        };
        let secs = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
        secs(usage.ru_utime) + secs(usage.ru_stime)
    };
    read(libc::RUSAGE_SELF) + read(libc::RUSAGE_CHILDREN)
}

#[cfg(test)]
mod pbf_fixture;
#[cfg(test)]
mod topology_repeat_tests;
#[cfg(test)]
mod topology_test_helpers;
#[cfg(test)]
mod topology_tests;
