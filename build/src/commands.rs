//! Dispatch manifest-selected preparation and native year-tree builders.
use crate::{
    aircraft, airport, barriers, cli::*, climate, dev4::Dev4, facilities, inputs as input_builders,
    obstacles, osm, railways, rasters, roads, ship_occupancy, source_outlines, source_tables,
    sources, structures, terrain, terrain_fine, traffic, weather, year, year_models,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(crate) fn run(arguments: &[String]) -> Result<(), String> {
    let (command, rest) = arguments.split_first().ok_or(
        "usage: qm-build COMMAND --year MANIFEST --sources ROOT --out OUTPUT [--key value ...]",
    )?;
    let options = Arguments::parse(rest)?;
    let out = PathBuf::from(options.get("out")?);
    if let Some(result) = run_metadata_command(command, &options, &out) {
        return result;
    }
    let inputs = year::YearInputs::read(
        Path::new(options.get("year")?),
        Path::new(options.get("sources")?),
    )?;
    if let Some(result) = run_model_fit_command(command, &options, &inputs, &out) {
        return result;
    }
    match command.as_str() {
        "terrain" | "obstacles" | "sources" => {
            run_spatial_tile_command(command, &options, &inputs, &out)
        }
        _ => run_prepared_command(command, &options, &inputs, &out),
    }
}

fn run_metadata_command(
    command: &str,
    options: &Arguments,
    out: &Path,
) -> Option<Result<(), String>> {
    match command {
        "year" => Some(crate::pipeline::build(options).map_err(|error| format!("{error:#}"))),
        "input-kinds" => Some(write_or_print(out, &year::Kind::typescript(), false)),
        "manifest" => Some(run_manifest(options, out)),
        "terrain-receipt" => Some((|| {
            let inputs = year::YearInputs::read(
                Path::new(options.get("year")?),
                Path::new(options.get("sources")?),
            )?;
            crate::terrain_completion::rebind(
                &inputs,
                out,
                &parse_squares(options.get("squares")?)?,
                options.get("from-manifest-sha256")?,
                Path::new(options.get("completion")?),
            )
        })()),
        "complete" => Some((|| {
            let path = Path::new(options.get("year")?);
            let inputs = year::YearInputs::read(path, Path::new(options.get("sources")?))?;
            source_tables::SourceTables::read(&inputs)?;
            inputs.check_published_tables(&Default::default())?;
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            tiles::mark_year_complete(out, &bytes, options.get("note")?)
        })()),
        _ => None,
    }
}

fn write_or_print(out: &Path, text: &str, newline: bool) -> Result<(), String> {
    if out == Path::new("-") {
        if newline {
            println!("{text}");
        } else {
            print!("{text}");
        }
        Ok(())
    } else {
        std::fs::write(out, text).map_err(|e| e.to_string())
    }
}

fn run_manifest(options: &Arguments, out: &Path) -> Result<(), String> {
    let path = Path::new(options.get("year")?);
    let manifest = year::Manifest::read(path)?;
    let mut projection: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let admitted = manifest
        .inputs
        .iter()
        .filter_map(|input| match manifest.admitted(&input.id) {
            Ok(true) => Some(Ok(input.id.as_str())),
            Ok(false) => None,
            Err(error) => Some(Err(error)),
        })
        .collect::<Result<HashSet<_>, _>>()?;
    projection["inputs"]
        .as_array_mut()
        .ok_or("manifest inputs must be an array")?
        .retain(|input| input["id"].as_str().is_some_and(|id| admitted.contains(id)));
    let json = serde_json::to_string(&projection).map_err(|e| e.to_string())?;
    write_or_print(out, &json, true)
}

fn run_model_fit_command(
    command: &str,
    options: &Arguments,
    inputs: &year::YearInputs,
    out: &Path,
) -> Option<Result<(), String>> {
    match command {
        "tagged-speed-table" => {
            Some(roads::tagged_speed_fit::fit(inputs, out).map_err(|e| e.to_string()))
        }
        "train-scale-table" => {
            Some(year_models::train_scale_fit::fit(inputs, out).map_err(|e| format!("{e:#}")))
        }
        "venue-seating-table" => {
            Some(year_models::venue_seating_fit::fit(inputs, out).map_err(|e| format!("{e:#}")))
        }
        "building-road-models" => {
            Some(year_models::road_model_fit::fit(inputs, out).map_err(|e| format!("{e:#}")))
        }
        "road-reference-counts" => {
            Some(year_models::road_reference_fit::fit(inputs, out).map_err(|e| format!("{e:#}")))
        }
        "hotel-trip-rate" => {
            Some(year_models::hotel_trip_rate_fit::fit(inputs, out).map_err(|e| format!("{e:#}")))
        }
        "bus-model-table" => {
            Some(year_models::bus_model_table::fit(inputs, out).map_err(|e| format!("{e:#}")))
        }
        "road-model-tables" => {
            Some(roads::calibration::build(inputs, out).map_err(|e| e.to_string()))
        }
        "road-speed-table" => Some((|| {
            roads::speed_validity::build(inputs, options.get("kind")?, out)
                .map_err(|e| e.to_string())
        })()),
        "structure-height-model" => Some((|| {
            let squares = parse_squares(options.get("squares")?)?;
            structures::height_calibration::fit(inputs, &squares, out).map_err(|e| e.to_string())
        })()),
        _ => None,
    }
}

fn run_spatial_tile_command(
    kind: &str,
    options: &Arguments,
    inputs: &year::YearInputs,
    out: &Path,
) -> Result<(), String> {
    let dev4 = Dev4 {
        prepared: match kind {
            "terrain" => PathBuf::new(),
            "obstacles" => inputs.required(crate::year::Kind::Structures)?.into(),
            _ => inputs.required(crate::year::Kind::Prepared)?.into(),
        },
        rasters: if kind == "obstacles" {
            PathBuf::new()
        } else {
            inputs.required(crate::year::Kind::Rasters)?.into()
        },
    };
    let squares = parse_squares(options.get("squares")?)?;
    let started = std::time::Instant::now();
    let written = match kind {
        "terrain" => terrain::build(&dev4, &squares, &national_models(inputs)?, out)?,
        "obstacles" => obstacles::build(
            &dev4,
            &barriers::Barriers::from_year(inputs)?,
            &squares,
            out,
        )?,
        "sources" => sources::build(
            (
                &dev4,
                &climate::Climate::load(inputs.required(crate::year::Kind::Climate)?)?,
                &sources::tent::FreightNetwork::load(inputs.required(crate::year::Kind::Tent)?)?,
                &sources::turbines::Turbines::load(inputs.required(crate::year::Kind::Turbines)?)?,
                &sources::water::Water::open(inputs.required(crate::year::Kind::Water)?)?,
                ship_occupancy::input_root(inputs)?,
                &source_tables::SourceTables::read(inputs)?,
            ),
            (
                inputs.required(crate::year::Kind::AirportTraffic)?,
                Some(inputs.required(crate::year::Kind::RoadTraffic)?),
                Some(&sources::bus::BusRoutes::load(
                    inputs.required(crate::year::Kind::Bus)?,
                )?),
                sources::Places {
                    facilities: &facilities::Dataset::open(inputs)?,
                    worship: Some(&sources::worship::WorshipSites::load(
                        inputs.required(crate::year::Kind::Worship)?,
                    )?),
                    venues: Some(&sources::venues::Venues::load(
                        inputs.required(crate::year::Kind::Venues)?,
                    )?),
                },
            ),
            &squares,
            (options.terrain(inputs, out)?, out),
        )?,
        other => return Err(format!("unknown kind {other}")),
    };
    if kind == "terrain" {
        crate::terrain_completion::write(inputs, out, &squares)?;
    }
    eprintln!(
        "{kind}: {written} tiles in {:.1} s",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn run_prepared_command(
    command: &str,
    options: &Arguments,
    inputs: &year::YearInputs,
    out: &Path,
) -> Result<(), String> {
    match command {
        "rail-movements" => {
            input_builders::rail_movements::convert(inputs, out, Path::new(options.get("scratch")?))
        }
        "prepare-railways" => {
            railways::build(inputs, &parse_squares(options.get("squares")?)?, out)
        }
        "road-observations" => {
            input_builders::road_observations::convert(inputs, out).map_err(|e| e.to_string())
        }
        "roads" => roads::build(inputs, &parse_squares(options.get("squares")?)?, out)
            .map_err(|e| e.to_string()),
        "structure-observations" => input_builders::structure_observations::convert(
            inputs,
            &parse_squares(options.get("squares")?)?,
            out,
        )
        .map_err(|e| e.to_string()),
        "structures" => {
            structures::prepare::build(inputs, &parse_squares(options.get("squares")?)?, out)
                .map_err(|e| e.to_string())
        }
        "facility-observations" => {
            input_builders::facility_observations::convert(inputs, out).map_err(|e| e.to_string())
        }
        "facilities" => {
            facilities::prepare::build(inputs, &parse_squares(options.get("squares")?)?, out)
                .map_err(|e| e.to_string())
        }
        "osm-regions" => {
            input_builders::osm_regions::convert(inputs, out).map_err(|e| e.to_string())
        }
        "osm" => osm::build(
            inputs,
            &parse_squares(options.get("squares")?)?,
            out,
            Path::new(options.get("scratch")?),
        )
        .map_err(|e| e.to_string()),
        "prepare-rasters" => rasters::build(inputs, &parse_squares(options.get("squares")?)?, out),
        "source-outlines" => source_outlines::build(
            &facilities::Dataset::open(inputs)?,
            &source_tables::Ranges::read(inputs)?,
            &parse_squares(options.get("squares")?)?,
            out,
        ),
        "add-ranges" => {
            let ranges = source_tables::Ranges::read(inputs)?;
            let fields =
                sources::ranges::Fields::of_year(&facilities::Dataset::open(inputs)?, &ranges)?;
            let (tiles, squares) = sources::add_ranges::build(
                &fields,
                &parse_squares(options.get("squares")?)?,
                (Path::new(options.get("base")?), out),
            )?;
            eprintln!("add-ranges: {tiles} tiles took a field's points, {squares} squares written");
            Ok(())
        }
        "ships" => {
            let count =
                ship_occupancy::build(inputs, &parse_squares(options.get("squares")?)?, out)?;
            eprintln!("ships: {count} occupancy cells");
            Ok(())
        }
        "weather" => weather::build(inputs, out),
        "bus" | "worship" | "venues" | "lodgings" => {
            crate::osm_auxiliary::build(command, inputs, out, Path::new(options.get("scratch")?))
        }
        "terrain-fine" => {
            let started = std::time::Instant::now();
            let models: Vec<&Path> = inputs
                .paths(crate::year::Kind::FineDem)?
                .iter()
                .map(PathBuf::as_path)
                .collect();
            let written = terrain_fine::build(
                &parse_squares(options.get("squares")?)?,
                &models,
                options.terrain(inputs, out)?,
                out,
            )?;
            eprintln!(
                "terrain-fine: {written} tiles in {:.1} s",
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
        "geoid" => aircraft::geoid::build(inputs.required(crate::year::Kind::Tiff)?, out),
        "aircraft-segments" | "aircraft-shuffle" | "aircraft-boxes" | "aircraft-events"
        | "aircraft-tracks" => crate::commands_aircraft::run(command, options, inputs, out),
        "aircraft-check" => crate::commands_aircraft_check::run(command, options, inputs, out),
        "traffic" => {
            let dev4 = Dev4 {
                prepared: inputs.required(crate::year::Kind::Prepared)?.into(),
                rasters: PathBuf::new(),
            };
            let started = std::time::Instant::now();
            let written = traffic::build(
                &source_tables::TripRates::read(inputs)?,
                &dev4,
                &parse_squares(options.get("squares")?)?,
                out,
            )?;
            eprintln!(
                "traffic: {written} squares in {:.1} s",
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
        "airport-traffic" => {
            let dev4 = Dev4 {
                prepared: inputs.required(crate::year::Kind::OsmGeography)?.into(),
                rasters: PathBuf::new(),
            };
            let window = inputs.manifest.window();
            let operations = airport::operations::Operations::read(
                inputs.required(crate::year::Kind::AirportOperations)?,
                &window,
            )?;
            let written = airport::build(
                &dev4,
                inputs.required(crate::year::Kind::Segments)?,
                &window,
                &parse_squares(options.get("squares")?)?,
                (options.terrain(inputs, out)?, out),
                &operations,
            )?;
            eprintln!("airport traffic: {written} squares with traffic");
            Ok(())
        }
        other => Err(format!("unknown command {other}")),
    }
}
