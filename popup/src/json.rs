//! One streamed click update as JSON: levels, precise shares, source records and read statistics.

use crate::building::{ExposedFacade, Facade};
use crate::update::Update;
use physics::bands::{PERIODS, lden_energy};
use serde_json::{Map, Value, json};
use tiles::geo::LocalFrame;
use tiles::sources::Layer;

/// A level rounded to 0.1 dB, `null` for silence.
fn level(energy_value: f64) -> Value {
    if energy_value > 0.0 {
        json!((100.0 * energy_value.log10()).round() / 10.0)
    } else {
        Value::Null
    }
}

fn lden(periods: &[f64; PERIODS]) -> Value {
    level(lden_energy(periods))
}

fn periods(object: &mut Map<String, Value>, energies: &[f64; PERIODS]) {
    for (name, value) in ["ld", "le", "ln"].iter().zip(energies) {
        object.insert((*name).into(), level(*value));
    }
    object.insert("lden".into(), lden(energies));
}

/// The contributor's label: its name, else its reference or address, else its class or type.
fn label(display: &Value) -> String {
    [
        "name",
        "ref",
        "address",
        "road_class",
        "rail_type",
        "building_type",
        "source_type",
    ]
    .iter()
    .filter_map(|key| display.get(*key).and_then(Value::as_str))
    .find(|text| !text.is_empty())
    .unwrap_or("")
    .to_string()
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
                object.insert((*name).into(), json!((share * 1000.0).round() / 1000.0));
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
/// façades' reflection apart), the air's absorption, the screening, the ground and the foliage in
/// calm air and bent down by the weather (dB, adding up to each state's level here, the façades'
/// last), those two levels, and per day, evening and night the share of the time downwind that
/// mixes them into what it delivers, `received` (none where the weather moves it by under 0.05 dB).
fn path_account(
    path: &crate::evaluate::Path,
    received: &[f64; PERIODS],
    reflection_db: f64,
) -> Value {
    let facades = physics::bands::energy(reflection_db);
    let lden = |energies: &[f64; PERIODS]| lden_energy(energies) / facades;
    let (free, air) = (lden(&path.free), lden(&path.air));
    let screened = path.screened.map(|state| lden(&state));
    let boundary = path.boundary.map(|state| lden(&state));
    let states = path.states.map(|state| lden(&state));
    let step = |to: f64, from: f64| {
        if to > 0.0 && from > 0.0 {
            json!((100.0 * (to / from).log10()).round() / 10.0)
        } else {
            Value::Null
        }
    };
    let percent = |period: usize| {
        let [calm, downwind] = path.states.map(|state| state[period]);
        let (quieter, louder) = (calm.min(downwind), calm.max(downwind));
        (quieter > 0.0 && louder > quieter * physics::bands::energy(0.05)).then(|| {
            let share = crate::percentiles::favourable_share(received[period], calm, downwind);
            (100.0 * share).round()
        })
    };
    json!({
        "free_lden": level(free),
        "air_db": step(air, free),
        "screening_db": [step(screened[0], air), step(screened[1], air)],
        "ground_db": [step(boundary[0], screened[0]), step(boundary[1], screened[1])],
        "foliage_db": [step(states[0], boundary[0]), step(states[1], boundary[1])],
        "facades_db": reflection_db,
        "lden": states.map(|state| state * facades).map(level),
        "bent_percent": [percent(0), percent(1), percent(2)],
    })
}

/// One shot of a range as it is heard at the click, per octave band (dB, the unweighted sound
/// exposure level, the mean of the range's firing points): the energy the range delivers in a day
/// over its shots a day. `None` for a source that is no range, and for a range nothing of which
/// was heard band by band.
fn shot_bands_db(display: &Value, contributor: &crate::update::Contributor) -> Option<Value> {
    display.get("weapons")?.as_str()?;
    let shots_per_day: f64 = (display.get("events_per_day")?.as_array()?.iter())
        .filter_map(Value::as_f64)
        .sum();
    let heard = contributor.band_hours.iter().any(|&hours| hours > 0.0);
    (shots_per_day > 0.0 && heard).then(|| {
        let level = |band: usize| {
            let exposure = contributor.band_hours[band] * 3_600.0 / shots_per_day;
            let unweighted = 10.0 * exposure.log10() - physics::bands::A_WEIGHTING_DB[band];
            (exposure > 0.0).then(|| (unweighted * 10.0).round() / 10.0)
        };
        json!(std::array::from_fn::<_, { physics::bands::BANDS }, _>(
            level
        ))
    })
}

/// What flies over the receiver: per band (maximum level at or above) the flights a day and at
/// night, their mean height above the ground there and type (none without flights); the
/// helicopters a day above the lowest band.
fn aircraft_events(cell: &tiles::aircraft_events::EventCell) -> Value {
    let per_day = |value: f32| (f64::from(value) * 1000.0).round() / 1000.0;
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

/// A receiver's [lat, lon] to 1e-7 degrees, a centimetre: it stands 0.1 m in front of its wall.
const RECEIVER_PER_DEGREE: f64 = 1e7;
/// An outline's to 1e-6 degrees, a decimetre: its vertices lie on the obstacles' 0.2 to 0.3 m step
/// lattice, and a decimetre is less than a pixel at any zoom the map shows. The Louvre's 2,308
/// vertices, the most of 5.65 million buildings in Paris, London, New York and Tel Aviv, then add
/// 48 kB to an update.
const OUTLINE_PER_DEGREE: f64 = 1e6;

/// A point of the click's frame (metres) as [lat, lon], rounded to `1 / per_degree` degrees.
fn lat_lon(frame: &LocalFrame, metres: [f64; 2], per_degree: f64) -> [f64; 2] {
    let (lat, lon) = frame.to_mercator(metres).to_degrees();
    [lat, lon].map(|degrees| (degrees * per_degree).round() / per_degree)
}

/// A façade receiver: [lat, lon] 0.1 m in front of its wall, the wall's outward bearing and the
/// receiver's index among the building's exposed ones.
fn facade_receiver(frame: &LocalFrame, facade: &Facade) -> Value {
    json!({
        "receiver": lat_lon(frame, facade.position, RECEIVER_PER_DEGREE),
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
        // The aircraft layer is one row of the list: its own Nden, shown when the row opens.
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
        // Unrounded Lden for the benchmark's error measurement (fast against exact).
        let weighted = lden_energy(&layer.energy);
        if weighted > 0.0 {
            object.insert(
                "lden_precise".into(),
                json!((10_000.0 * weighted.log10()).round() / 1000.0),
            );
        }
        let omitted = lden(&[0, 1, 2].map(|p| layer.energy[p] + layer.omitted_bound[p]));
        object.insert("lden_upper".into(), omitted);
        object.insert("evaluated".into(), json!(layer.evaluated));
        object.insert("candidates".into(), json!(layer.candidates));
        layers.push(Value::Object(object));
    }
    let mut contributors = Vec::new();
    for row in &update.rows {
        let contributor = row.principal();
        let parts_display = row
            .parts
            .iter()
            .map(|part| (update.display_record)(part.display, part.layer))
            .collect::<Result<Vec<Value>, String>>()?;
        let mut display = parts_display[0].clone();
        // An object is named by its first part that has a name (a bar's building may have none).
        let named = |display: &Value| {
            let name = display.get("name").and_then(Value::as_str);
            name.filter(|name| !name.is_empty()).map(str::to_string)
        };
        if named(&display).is_none()
            && let Some(name) = parts_display.iter().find_map(named)
        {
            display["name"] = json!(name);
        }
        let mut object = Map::new();
        object.insert(
            "id".into(),
            json!(format!("{:016x}", contributor.group_key)),
        );
        object.insert("source_type".into(), json!(contributor.layer.name()));
        object.insert("name".into(), json!(label(&display)));
        object.insert(
            "subtype".into(),
            display
                .get("road_class")
                .or_else(|| display.get("subtype"))
                .cloned()
                .unwrap_or(Value::Null),
        );
        object.insert("distance_m".into(), json!(row.distance_m().round()));
        let mut received = Map::new();
        periods(&mut received, &row.energy());
        object.insert(
            "received_lden".into(),
            received.get("lden").cloned().unwrap_or(Value::Null),
        );
        object.insert("received".into(), Value::Object(received));
        if let Some(own) = row.nden_sone {
            object.insert("nden_sone".into(), json!(sone(own)));
        }
        if let Some(part) = row.share {
            object.insert("share".into(), json!(part));
        }
        if update.building.is_none() {
            object.insert(
                "path".into(),
                path_account(&row.path(), &row.energy(), update.reflection_db),
            );
        }
        if let Some(bands) = shot_bands_db(&display, contributor) {
            object.insert("shot_bands_db".into(), bands);
        }
        if let Some(heard) = contributor.heard {
            let rate = |value: f64| (value * 100.0).round() / 100.0;
            object.insert(
                "heard".into(),
                json!({
                    "per_hour": {"day": rate(heard.per_hour[0]), "evening": rate(heard.per_hour[1]),
                        "night": rate(heard.per_hour[2])},
                    "steady": heard.steady,
                }),
            );
        }
        object.insert("metadata".into(), display);
        // An object of several sources: each part, the largest share first, with its display,
        // what it delivers and its share.
        if row.parts.len() > 1 {
            let mut parts = Vec::new();
            for (part, metadata) in row.parts.iter().zip(parts_display) {
                let mut levels = Map::new();
                periods(&mut levels, &part.energy);
                parts.push(json!({
                    "id": format!("{:016x}", part.group_key),
                    "source_type": part.layer.name(),
                    "metadata": metadata,
                    "received": levels,
                    // Its share of the row's loudness (of the click's, the row has its own).
                    "share": part
                        .share
                        .zip(row.share.filter(|whole| *whole > 0.0))
                        .map(|(part, whole)| part / whole),
                }));
            }
            object.insert("parts".into(), Value::Array(parts));
        }
        // What the map draws of it as lines of [lat, lon], one point for a point source: all of it
        // within the reach in the final update (what the shared budget leaves it, maybe nothing),
        // its loudest pieces before.
        let degrees = |metres: &[f64; 2]| {
            let (lat, lon) = update.frame.to_mercator(*metres).to_degrees();
            json!([(lat * 1e6).round() / 1e6, (lon * 1e6).round() / 1e6])
        };
        let geometry: Vec<Value> = if update.partial {
            let mut pieces = contributor.pieces.clone();
            crate::selection::loudest_pieces(&mut pieces);
            pieces
                .iter()
                .map(|(ends, _)| {
                    if ends[0] == ends[1] {
                        json!([degrees(&ends[0])])
                    } else {
                        json!([degrees(&ends[0]), degrees(&ends[1])])
                    }
                })
                .collect()
        } else {
            row.parts
                .iter()
                .flat_map(|part| part.lines.iter())
                .map(|line| Value::Array(line.iter().map(degrees).collect()))
                .collect()
        };
        object.insert("geometry".into(), Value::Array(geometry));
        contributors.push(Value::Object(object));
    }
    let piece_reflection_db = update
        .arrival
        .as_ref()
        .and_then(|arrival| arrival.facade)
        .map_or(update.reflection_db, |facade| facade.reflection_db);
    let mut pieces = Vec::new();
    for piece in &update.pieces {
        let ends: Vec<[f64; 2]> = piece
            .candidate
            .ends_m
            .iter()
            .take(if piece.candidate.line { 2 } else { 1 })
            .map(|&end| {
                let (lat, lon) = update.frame.to_mercator(end).to_degrees();
                [(lat * 1e7).round() / 1e7, (lon * 1e7).round() / 1e7]
            })
            .collect();
        let mut received = Map::new();
        periods(&mut received, &piece.energy);
        let mut emission = Map::new();
        periods(&mut emission, &piece.emission);
        let trace = piece.trace.as_ref().map(|trace| {
            json!({
                "receiver_altitude_m": (trace.receiver_altitude_m * 10.0).round() / 10.0,
                "ray": trace.ray_m.map(|end| {
                    let (lat, lon) = update.frame.to_mercator(end).to_degrees();
                    [(lat * 1e6).round() / 1e6, (lon * 1e6).round() / 1e6]
                }),
            })
        });
        let candidate = &piece.candidate;
        let metadata =
            (update.display_record)(candidate.display, candidate.layer).unwrap_or(Value::Null);
        pieces.push(json!({
            "metadata": metadata,
            "trace": trace,
            "source_type": candidate.layer.name(),
            "id": format!("{:016x}", candidate.group_key),
            "ends": ends,
            "distance_m": (candidate.distance_m * 10.0).round() / 10.0,
            // Every ray the piece was summed over: [lat, lon] it leaves from, the in-plane angle
            // it stands for (rad, 0 for a point), the Lden it delivers and its terms (dB: ground
            // and screening calm and bent, screening alone calm and bent, air; slant m; tree
            // crowns calm and bent, dB).
            "rays": piece.rays.iter().map(|ray| {
                let (lat, lon) = update.frame.to_mercator(ray.from_m).to_degrees();
                let tenth = |value: f64| (value * 10.0).round() / 10.0;
                let t = &ray.terms;
                let terms = json!([
                    tenth(t.boundary_db[0]), tenth(t.boundary_db[1]),
                    tenth(t.without_ground_db[0]), tenth(t.without_ground_db[1]),
                    tenth(t.air_db), t.slant_m.round(),
                    tenth(t.foliage_db[0]), tenth(t.foliage_db[1]),
                ]);
                let mut listed = json!([(lat * 1e6).round() / 1e6, (lon * 1e6).round() / 1e6,
                    (ray.angle_rad * 1e6).round() / 1e6, lden(&ray.energy), terms]);
                // The asked piece's rays: the ground (distance from the source m, altitude m, G),
                // the source's altitude and the walls (distance m, height m, a building's) under each.
                if let Some(profile) = &ray.profile {
                    let metres = |value: f64| (value * 10.0).round() / 10.0;
                    listed.as_array_mut().expect("an array").push(json!({
                        "ground": profile.ground.iter().map(|[distance, altitude, g]| {
                            json!([metres(*distance), metres(*altitude), (g * 100.0).round() / 100.0])
                        }).collect::<Vec<_>>(),
                        "source_altitude_m": metres(profile.source_altitude_m),
                        "walls": profile.walls.iter().map(|(distance, height, building)| {
                            json!([metres(*distance), metres(*height), building])
                        }).collect::<Vec<_>>(),
                    }));
                }
                listed
            }).collect::<Vec<_>>(),
            "received": received,
            "path": path_account(&piece.path, &piece.energy, piece_reflection_db),
            "emission": emission,
        }));
    }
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
                "sel_db": (flight.sel_db * 10.0).round() / 10.0,
                "lmax_db": (flight.lmax_db * 10.0).round() / 10.0,
                "closest_m": flight.closest_m.round(),
                "altitude_m": flight.altitude_m.round(),
                "track": flight.track.iter().map(|line| {
                    line.iter().map(|[lat, lon]| {
                        [(lat * 1e5).round() / 1e5, (lon * 1e5).round() / 1e5]
                    }).collect::<Vec<_>>()
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut totals = Map::new();
    periods(&mut totals, &total);
    let statistics = &update.statistics;
    let line = json!({
        "seq": sequence,
        "partial": update.partial,
        "center": [update.lat, update.lon],
        "elevation_m": ((update.receiver_altitude_m - crate::answer::RECEIVER_HEIGHT_M) * 10.0).round() / 10.0,
        "building": update.building.map(|(click, footprint)| {
            // Its outline, as the map draws it: each ring closed, the exterior first.
            let outline: Vec<Vec<[f64; 2]>> = (footprint.rings.iter())
                .map(|ring| {
                    (ring.points.iter())
                        .map(|&point| lat_lon(&update.frame, point, OUTLINE_PER_DEGREE))
                        .collect()
                })
                .collect();
            let mut building = json!({
                "id": format!("{:016x}", click.footprint_id),
                "height_m": (click.height_m * 10.0).round() / 10.0,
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
            "alpha_db_per_km": weather.alpha_db_per_km.map(|alpha| (alpha * 100.0).round() / 100.0),
        })),
        "total_lden": totals.get("lden"),
        "total": totals,
        "sources": layers,
        "percentiles": update.percentiles.map(|p| {
            let periods = |levels: [f64; PERIODS]| {
                let round = |value: f64| value.is_finite().then(|| (value * 10.0).round() / 10.0);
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
    let mut line = line;
    if let Some(surroundings) = update.surroundings {
        line["surroundings"] = json!({
            "radius_m": surroundings.radius_m,
            "nden_sone": surroundings.nden_sone.map(sone),
            "lden": surroundings
                .lden_energy
                .map(|value| if value > 0.0 { level(value) } else { json!(0.0) })
                .unwrap_or(Value::Null),
        });
    }
    if !pieces.is_empty() {
        line["pieces"] = Value::Array(pieces);
    }
    // How the asked source's sound arrives in calm air: the share of its energy whose rays see the
    // point, bend over a building or wall, or over terrain, and what the screening takes of each.
    if let Some(arrival) = &update.arrival {
        let calm: f64 = arrival.edges.iter().map(|edge| edge[2]).sum();
        let mut arrival_json = json!({
            "pieces": arrival.pieces,
            "edges": crate::listing::EDGES
                .iter()
                .zip(&arrival.edges)
                .filter(|(_, edge)| edge[2] > 0.0)
                .map(|(name, edge)| json!({
                    "edge": name,
                    "share": edge[2] / calm,
                    "screening_db": (100.0 * (edge[1] / edge[0]).log10()).round() / 10.0,
                }))
                .collect::<Vec<_>>(),
        });
        if let Some(facade) = &arrival.facade {
            arrival_json["facade"] = facade_receiver(&update.frame, facade);
        }
        line["arrival"] = arrival_json;
    }
    Ok(line.to_string())
}

#[cfg(test)]
#[path = "json_tests.rs"]
mod tests;
