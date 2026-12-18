//! One streamed click update as JSON: levels, precise shares, source records and read statistics.

mod pieces;
mod rows;

use crate::building::{ExposedFacade, Facade};
use crate::update::Update;
use physics::bands::{PERIODS, lden_energy};
use pieces::{arrival_json, piece_json};
use rows::row_json;
use serde_json::{Map, Value, json};
use tiles::geo::LocalFrame;
use tiles::sources::Layer;

/// An energy, or a ratio of two, as decibels to 0.1 dB. Every level a visitor reads is rounded
/// here as the percentiles' are, from 10 lg: 100 lg rounds a level on a rounding boundary the
/// other way, and a steady place's L50 then reads 0.1 dB off its Ld.
fn tenth_db(energy_value: f64) -> f64 {
    tenth(10.0 * energy_value.log10())
}

/// A level rounded to 0.1 dB, none (`null`) for silence.
fn level(energy_value: f64) -> Option<f64> {
    (energy_value > 0.0).then(|| tenth_db(energy_value))
}

fn lden(periods: &[f64; PERIODS]) -> Option<f64> {
    level(lden_energy(periods))
}

fn periods(object: &mut Map<String, Value>, energies: &[f64; PERIODS]) {
    for (name, value) in ["ld", "le", "ln"].iter().zip(energies) {
        object.insert((*name).into(), level(*value).into());
    }
    object.insert("lden".into(), lden(energies).into());
}

/// The aircraft layer's kinds as their shares of its Lden energy (to 0.1 %, so the largest stays
/// the largest), those of at least 0.5 %.
fn aircraft_kinds(kinds: &[f64; 5]) -> Value {
    const NAMES: [&str; 5] = [
        "airliners",
        "regional_business_jets",
        "propeller",
        "helicopters",
        "ground",
    ];
    let total: f64 = kinds.iter().sum();
    let mut object = Map::new();
    if total > 0.0 {
        for (name, part) in NAMES.iter().zip(kinds) {
            let share = part / total;
            if share >= 0.005 {
                object.insert((*name).into(), json!(rounded(share, 1000.0)));
            }
        }
    }
    Value::Object(object)
}

/// A loudness to three significant digits (0.432, 4.32, 43.2); the visitor reads two.
fn sone(value: f64) -> f64 {
    let digits = (2 - value.max(0.001).log10().floor() as i32).max(0);
    let scale = 10f64.powi(digits);
    (value * scale).round() / scale
}

/// How a contributor's sound reaches the click, in Lden: its level over distance alone (the
/// façades' reflection apart), then what the air's absorption, the screening, the ground and the
/// foliage take of it in calm air and bent down by the weather and what the façades add (dB), the
/// two levels it ends in, and per day, evening and night the share of the time downwind that
/// mixes them into what it delivers, `received` (none where the weather moves it by under 0.05 dB).
/// A term is the step between two levels of the sound on its way, each rounded as it is printed,
/// so the terms add up to the level they end in to the last digit and none changes its sign:
/// each rounded on its own, they miss the level by up to 0.3 dB.
fn path_account(
    path: &crate::evaluate::Path,
    received: &[f64; PERIODS],
    reflection_db: f64,
) -> Value {
    let step = |to: Option<f64>, from: Option<f64>| Some(tenth(to? - from?));
    // The façades' reflection is in every sum of the path, and is told as the place's one number,
    // the same in every row and state: the level over distance alone is the first sum less it.
    let facades_db = tenth(reflection_db);
    let free = lden(&path.free);
    let air = lden(&path.air);
    let screened = path.screened.map(|state| lden(&state));
    let boundary = path.boundary.map(|state| lden(&state));
    let states = path.states.map(|state| lden(&state));
    let percent = |period: usize| {
        let [calm, downwind] = path.states.map(|state| state[period]);
        let (quieter, louder) = (calm.min(downwind), calm.max(downwind));
        (quieter > 0.0 && louder > quieter * physics::bands::energy(0.05)).then(|| {
            let share = crate::percentiles::favourable_share(received[period], calm, downwind);
            (100.0 * share).round()
        })
    };
    json!({
        "free_lden": free.map(|with_facades| tenth(with_facades - facades_db)),
        "air_db": step(air, free),
        "screening_db": [step(screened[0], air), step(screened[1], air)],
        "ground_db": [step(boundary[0], screened[0]), step(boundary[1], screened[1])],
        "foliage_db": [step(states[0], boundary[0]), step(states[1], boundary[1])],
        "facades_db": facades_db,
        "lden": states,
        "bent_percent": [percent(0), percent(1), percent(2)],
    })
}

/// What flies over the receiver: per band (maximum level at or above) the flights a day and at
/// night, their mean height above the ground there and type (none without flights); the
/// helicopters a day above the lowest band.
fn aircraft_events(cell: &tiles::aircraft_events::EventCell) -> Value {
    let per_day = |value: f32| rounded(f64::from(value), 1000.0);
    let bands = &cell.bands;
    json!({
        "above_db": tiles::aircraft_events::EVENT_BANDS_DB,
        "per_day": bands.map(|band| per_day(band.per_day)),
        "night": bands.map(|band| per_day(band.night_per_day)),
        "height_m": bands.map(|band| (band.per_day > 0.0).then_some(band.height_m)),
        "type": bands.map(|band| {
            band.designator
                .map(|designator| String::from_utf8_lossy(&designator).trim().to_string())
        }),
        "helicopters_per_day": per_day(cell.helicopters_per_day),
    })
}

/// A number to the nearest `1 / per_unit`.
fn rounded(value: f64, per_unit: f64) -> f64 {
    (value * per_unit).round() / per_unit
}

/// A number to a tenth (dB, m).
fn tenth(value: f64) -> f64 {
    rounded(value, 10.0)
}

/// A group's or a footprint's id as the list and the map name it: 16 hex digits.
fn hex_id(key: u64) -> String {
    format!("{key:016x}")
}

/// [lat, lon] to 1e-7 degrees, a centimetre: a façade receiver (it stands 0.1 m in front of its
/// wall) and an opened row's piece's ends.
const CENTIMETRE_PER_DEGREE: f64 = 1e7;
/// [lat, lon] to 1e-6 degrees, a decimetre: what the map draws (outlines, lines, rays). An
/// outline's vertices lie on the obstacles' 0.2 to 0.3 m step lattice, and a decimetre is less
/// than a pixel at any zoom the map shows. The Louvre's 2,308 vertices, the most of 5.65 million
/// buildings in Paris, London, New York and Tel Aviv, then add 48 kB to an update.
const DECIMETRE_PER_DEGREE: f64 = 1e6;

/// A point of the click's frame (metres) as [lat, lon], rounded to `1 / per_degree` degrees.
fn lat_lon(frame: &LocalFrame, metres: [f64; 2], per_degree: f64) -> [f64; 2] {
    let (lat, lon) = frame.to_mercator(metres).to_degrees();
    [lat, lon].map(|degrees| rounded(degrees, per_degree))
}

/// A façade receiver: [lat, lon] 0.1 m in front of its wall, the wall's outward bearing and the
/// receiver's index among the building's exposed ones.
fn facade_receiver(frame: &LocalFrame, facade: &Facade) -> Value {
    json!({
        "receiver": lat_lon(frame, facade.position, CENTIMETRE_PER_DEGREE),
        "bearing_deg": facade.outward_bearing_deg.round(),
        "index": facade.index,
    })
}

/// A façade receiver with its own levels, named as the click's are.
fn exposed_facade(frame: &LocalFrame, exposed: &ExposedFacade) -> Value {
    let mut levels = Map::new();
    periods(&mut levels, &exposed.energy);
    let mut object = facade_receiver(frame, &exposed.facade);
    object["total_lden"] = levels["lden"].clone();
    object["total"] = Value::Object(levels);
    object
}

pub fn update_line(update: &Update, sequence: usize) -> Result<String, String> {
    let mut total = [0.0; PERIODS];
    let mut layers = Vec::new();
    for layer in &update.layers {
        for (sum, value) in total.iter_mut().zip(layer.energy) {
            *sum += value;
        }
        let mut object = Map::new();
        object.insert("source_type".into(), json!(layer.layer.name()));
        periods(&mut object, &layer.energy);
        // A layer's own Nden alone, shown when its row opens (the aircraft layer is one row).
        if let Some(own) = layer.nden_sone {
            object.insert("nden_sone".into(), json!(sone(own)));
        }
        if let Some(part) = layer.share {
            object.insert("share".into(), json!(part));
        }
        // What the list leaves out of a ground layer: its last row.
        if let Some(energy) = layer.unlisted {
            let mut unlisted = Map::new();
            periods(&mut unlisted, &energy);
            object.insert("unlisted".into(), Value::Object(unlisted));
            object.insert("unlisted_sources".into(), json!(layer.unlisted_sources));
        }
        if let (Layer::Aircraft, Some(kinds)) = (layer.layer, update.aircraft_kinds) {
            object.insert("kinds".into(), aircraft_kinds(&kinds));
        }
        if let (Layer::Aircraft, Some(events)) = (layer.layer, &update.aircraft_events) {
            object.insert("events".into(), aircraft_events(events));
        }
        // Lden to a thousandth of a decibel for the benchmark's error measurement (fast against
        // exact).
        let weighted = lden_energy(&layer.energy);
        if weighted > 0.0 {
            object.insert(
                "lden_precise".into(),
                json!((10_000.0 * weighted.log10()).round() / 1000.0),
            );
        }
        let omitted = lden(&[0, 1, 2].map(|p| layer.energy[p] + layer.omitted_bound[p]));
        object.insert("lden_upper".into(), omitted.into());
        object.insert("evaluated".into(), json!(layer.evaluated));
        object.insert("candidates".into(), json!(layer.candidates));
        layers.push(Value::Object(object));
    }
    let contributors = (update.rows.iter())
        .map(|row| row_json(update, row))
        .collect::<Result<Vec<Value>, String>>()?;
    let piece_reflection_db = update
        .arrival
        .as_ref()
        .and_then(|arrival| arrival.facade)
        .map_or(update.reflection_db, |facade| facade.reflection_db);
    let pieces: Vec<Value> = (update.pieces.iter())
        .map(|piece| piece_json(update, piece, piece_reflection_db))
        .collect();
    let period_names = ["day", "evening", "night"];
    let flights: Vec<Value> = update
        .flights
        .iter()
        .map(|flight| {
            json!({
                "icao": format!("{:06x}", flight.icao),
                "callsign": flight.callsign,
                "type": flight.type_designator,
                "start_unix": flight.start_unix,
                "period": period_names.get(usize::from(flight.period)).copied().unwrap_or(""),
                "sel_db": tenth(flight.sel_db),
                "lmax_db": tenth(flight.lmax_db),
                "closest_m": flight.closest_m.round(),
                "altitude_m": flight.altitude_m.round(),
                "track": flight.track.iter().map(|line| {
                    line.iter().map(|[lat, lon]| {
                        [rounded(*lat, 1e5), rounded(*lon, 1e5)]
                    }).collect::<Vec<_>>()
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut totals = Map::new();
    periods(&mut totals, &total);
    let statistics = &update.statistics;
    let mut line = json!({
        "seq": sequence,
        "partial": update.partial,
        "center": [update.lat, update.lon],
        "elevation_m": tenth(update.receiver_altitude_m - crate::answer::RECEIVER_HEIGHT_M),
        "building": update.building.map(|(click, footprint)| {
            // Its outline, as the map draws it: each ring closed, the exterior first.
            let outline: Vec<Vec<[f64; 2]>> = (footprint.rings.iter())
                .map(|ring| {
                    (ring.points.iter())
                        .map(|&point| lat_lon(&update.frame, point, DECIMETRE_PER_DEGREE))
                        .collect()
                })
                .collect();
            let mut building = json!({
                "id": hex_id(click.footprint_id),
                "height_m": tenth(click.height_m),
                "facade_receivers": click.receivers,
                "outline": outline,
            });
            if let Some(exposure) = &update.facade_exposure {
                building["most_exposed"] = exposed_facade(&update.frame, &exposure.most);
                building["least_exposed"] = exposed_facade(&update.frame, &exposure.least);
            }
            building
        }),
        "reflection_db": update.reflection_db,
        // The place's weather (final update): the percent of each period the weather bends sound
        // down along each of 16 bearings (the direction the sound travels, clockwise from north),
        // and the air's absorption per octave band (dB/km).
        "weather": update.weather.map(|weather| json!({
            "favourable_percent": weather.favourable.by_sector.map(|row| row.map(|p| (p * 100.0).round() as u8)),
            "alpha_db_per_km": weather.alpha_db_per_km.map(|alpha| rounded(alpha, 100.0)),
        })),
        "total_lden": totals.get("lden"),
        "total": totals,
        "sources": layers,
        "percentiles": update.percentiles.map(|p| {
            let periods = |levels: [f64; PERIODS]| {
                let round = |value: f64| value.is_finite().then(|| tenth(value));
                json!({"day": round(levels[0]), "evening": round(levels[1]), "night": round(levels[2])})
            };
            json!({"l5": periods(p.l5), "l10": periods(p.l10), "l50": periods(p.l50), "l90": periods(p.l90)})
        }),
        "loudness": update.loudness.as_ref().map(|loudness| {
            let mean = loudness.mean_sone;
            json!({"mean_sone": {"day": sone(mean[0]), "evening": sone(mean[1]), "night": sone(mean[2])},
                "nden_sone": sone(loudness.nden_sone)})
        }),
        "rest_share": update.rest_share,
        "top_contributors": contributors,
        "top_flights": flights,
        "stats": {
            "rings": statistics.rings_read,
            "reads": statistics.reads,
            "bytes": statistics.bytes,
            "read_ms": (statistics.read_seconds * 1000.0).round(),
            "candidate_ms": (statistics.candidate_seconds * 1000.0).round(),
            "evaluate_ms": (statistics.evaluate_seconds * 1000.0).round(),
            "elapsed_ms": (statistics.elapsed_seconds * 1000.0).round(),
        },
    });
    if let Some(surroundings) = update.surroundings {
        line["surroundings"] = json!({
            "radius_m": surroundings.radius_m,
            "nden_sone": surroundings.nden_sone.map(sone),
            "lden": surroundings.lden_energy.map(|value| level(value).unwrap_or(0.0)),
        });
    }
    if !pieces.is_empty() {
        line["pieces"] = Value::Array(pieces);
    }
    if let Some(arrival) = &update.arrival {
        line["arrival"] = arrival_json(&update.frame, arrival);
    }
    Ok(line.to_string())
}

#[cfg(test)]
#[path = "json_tests.rs"]
mod tests;
