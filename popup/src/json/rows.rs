//! A row of the visitor's list as JSON: its object named by its parts, what it delivers, its share,
//! how its sound reaches the click, its parts and what the map draws of it.

use super::{DECIMETRE_PER_DEGREE, hex_id, lat_lon, path_account, periods, sone, tenth};
use crate::rows::Row;
use crate::update::Update;
use serde_json::{Map, Value, json};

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

/// One shot of a range as it is heard at the click, per octave band (dB, the unweighted sound
/// exposure level, the mean of the range's firing points): the energy the range delivers in a day
/// over its shots a day. `None` for a source that is no range, and for a range nothing of which
/// was heard band by band.
pub(super) fn shot_bands_db(
    display: &Value,
    contributor: &crate::update::Contributor,
) -> Option<Value> {
    display.get("weapons")?.as_str()?;
    let shots_per_day: f64 = (display.get("events_per_day")?.as_array()?.iter())
        .filter_map(Value::as_f64)
        .sum();
    let heard = contributor.band_hours.iter().any(|&hours| hours > 0.0);
    (shots_per_day > 0.0 && heard).then(|| {
        let level = |band: usize| {
            let exposure = contributor.band_hours[band] * 3_600.0 / shots_per_day;
            let unweighted = 10.0 * exposure.log10() - physics::bands::A_WEIGHTING_DB[band];
            (exposure > 0.0).then(|| tenth(unweighted))
        };
        json!(std::array::from_fn::<_, { physics::bands::BANDS }, _>(
            level
        ))
    })
}

/// One row of the visitor's list: its object named by its parts, what it delivers and how, its
/// share, its parts, and what the map draws of it.
pub(super) fn row_json(update: &Update, row: &Row) -> Result<Value, String> {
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
    object.insert("id".into(), json!(hex_id(contributor.group_key)));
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
                "id": hex_id(part.group_key),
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
    let degrees = |metres: &[f64; 2]| json!(lat_lon(&update.frame, *metres, DECIMETRE_PER_DEGREE));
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
    Ok(Value::Object(object))
}
