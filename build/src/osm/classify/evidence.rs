//! Shared tag admission and source classes for roads, rail, power and special leisure.

use super::{FeatureType, Tags};

pub fn keep_model_tag(family: &FeatureType, key: &str) -> bool {
    let geometry = matches!(
        key,
        "layer"
            | "bridge"
            | "tunnel"
            | "embankment"
            | "cutting"
            | "height"
            | "width"
            | "bridge:structure"
            | "bridge:movable"
            | "maxheight"
    );
    match family {
        FeatureType::Road => {
            geometry
                || key.starts_with("maxspeed:")
                || matches!(key, "source:maxspeed" | "zone:maxspeed")
        }
        FeatureType::Railway => {
            geometry
                || key.starts_with("railway:")
                || matches!(
                    key,
                    "railway"
                        | "usage"
                        | "service"
                        | "tracktype"
                        | "surface"
                        | "embedded_rails"
                        | "heritage"
                        | "historic"
                )
        }
        FeatureType::Industrial | FeatureType::WindTurbine => {
            key.starts_with("generator:")
                || key.starts_with("plant:")
                || lifecycle_key(key)
                || military_lifecycle_key(key)
                || matches!(
                    key,
                    "power"
                        | "substation"
                        | "voltage"
                        | "rating"
                        | "transformer"
                        | "military"
                        | "access"
                        | "hazard"
                        | "boundary"
                        | "area"
                        | "indoor"
                        | "building"
                        | "seamark:type"
                        | "end_date"
                )
        }
        FeatureType::Building => {
            matches!(key, "sport" | "indoor") || keep_model_tag(&FeatureType::Industrial, key)
        }
        FeatureType::Leisure => {
            key.starts_with("shooting:")
                || matches!(
                    key,
                    "highway" | "sport" | "shooting" | "building" | "indoor" | "area" | "surface"
                )
        }
        _ => false,
    }
}

fn lifecycle_key(key: &str) -> bool {
    [
        "disused",
        "abandoned",
        "historic",
        "razed",
        "demolished",
        "construction",
        "proposed",
        "was",
        "former",
        "ruins",
    ]
    .iter()
    .any(|prefix| key == *prefix || key.strip_prefix(prefix).is_some_and(|s| s.starts_with(':')))
}

const MILITARY_LIFECYCLE: [(&str, &str, &str); 12] = [
    ("disused", "disused:military", "disused:landuse"),
    ("abandoned", "abandoned:military", "abandoned:landuse"),
    ("historic", "historic:military", "historic:landuse"),
    ("razed", "razed:military", "razed:landuse"),
    ("demolished", "demolished:military", "demolished:landuse"),
    (
        "construction",
        "construction:military",
        "construction:landuse",
    ),
    ("proposed", "proposed:military", "proposed:landuse"),
    ("was", "was:military", "was:landuse"),
    ("former", "former:military", "former:landuse"),
    ("removed", "removed:military", "removed:landuse"),
    ("ruins", "ruins:military", "ruins:landuse"),
    ("destroyed", "destroyed:military", "destroyed:landuse"),
];

fn military_lifecycle_key(key: &str) -> bool {
    MILITARY_LIFECYCLE.iter().any(|&(prefix, _, _)| {
        key == prefix || key.strip_prefix(prefix).is_some_and(|s| s.starts_with(':'))
    })
}

fn truthy_tag(value: &str) -> bool {
    !matches!(value, "no" | "false" | "0" | "")
}

/// True for the existing emitting industrial, power, quarry, farmyard, landfill, port and rail-yard
/// tags that must retain their emitting path even when co-tagged with `military=*`.
pub fn is_emitting_industrial<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> bool {
    matches!(
        tag("landuse"),
        Some("industrial" | "quarry" | "farmyard" | "landfill" | "port" | "harbour")
    ) || is_railway_yard(&tag)
        || matches!(tag("man_made"), Some("works" | "wastewater_plant"))
        || is_power_or_inactive_industry(&tag)
        || is_turbine(&tag)
}

fn is_military_range_value(value: &str) -> bool {
    matches!(value, "range" | "training_area" | "danger_area")
}

fn has_military_inactive_lookup<'a>(tag: &impl Fn(&str) -> Option<&'a str>) -> bool {
    tag("end_date").is_some_and(truthy_tag)
        || MILITARY_LIFECYCLE.iter().any(|&(prefix, mil_key, lu_key)| {
            tag(prefix).is_some_and(truthy_tag)
                || tag(mil_key).is_some_and(truthy_tag)
                || tag(lu_key).is_some_and(truthy_tag)
        })
}

/// True when any active or lifecycle-prefixed military firing/training/danger tag is present, or
/// when an inactive `landuse=military` site carries a shooting tag, so military facilities never
/// fall through to the civilian 20,000 shots/yr shooting emitter.
pub fn has_military_shooting_veto_lookup<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> bool {
    tag("military").is_some_and(is_military_range_value)
        || MILITARY_LIFECYCLE
            .iter()
            .any(|&(_, mil_key, _)| tag(mil_key).is_some_and(is_military_range_value))
        || (tag("landuse") == Some("military") && has_military_inactive_lookup(&tag))
        || MILITARY_LIFECYCLE
            .iter()
            .any(|&(_, _, lu_key)| tag(lu_key) == Some("military"))
}

pub fn has_military_shooting_veto<'a>(tags: &[(&'a str, &'a str)]) -> bool {
    has_military_shooting_veto_lookup(|key| tags.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v))
}

fn has_indoor_shooting_tag(tags: &[(&str, &str)]) -> bool {
    tags.iter().any(|&(k, v)| {
        (k == "shooting" || k.starts_with("shooting:"))
            && v.split([';', ',', '/']).any(|part| {
                matches!(
                    normalized_sport_token(part).as_str(),
                    "indoor" | "indoor_range" | "virtual"
                )
            })
    })
}

/// One universal admission rule for active open-air military firing ranges, training areas and
/// danger areas: keeps real land ranges, drops barracks/bases/bunkers/bare `landuse=military`,
/// inactive/lifecycle ranges, roofed or indoor ranges, offshore sea boxes, and non-firing UXO/
/// minefield/nuclear/buffer-zone overlays.
pub fn is_active_military_range<'a>(tags: &[(&'a str, &'a str)]) -> bool {
    let tag = |key: &str| tags.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v);
    let Some(military) = tag("military").filter(|v| is_military_range_value(v)) else {
        return false;
    };
    if is_emitting_industrial(tag) || has_military_inactive_lookup(&tag) {
        return false;
    }
    if tag("building").is_some_and(|v| v != "no")
        || tag("indoor").is_some_and(|v| v != "no")
        || has_indoor_shooting_tag(tags)
        || tag("area") == Some("no")
        || tag("seamark:type").is_some()
    {
        return false;
    }
    let firing_hazard = matches!(
        tag("hazard"),
        Some("shooting_range" | "firing_range" | "firing" | "shooting")
    );
    if let Some(hazard) = tag("hazard")
        && !firing_hazard
        && hazard != "yes"
    {
        return false;
    }
    if military == "danger_area" {
        match tag("boundary") {
            Some("protected_area" | "military") => return false,
            Some("hazard") if !firing_hazard => return false,
            Some("civil") if tag("landuse") != Some("military") => return false,
            _ => {}
        }
    }
    true
}

pub fn is_active_military_range_map(tags: &Tags) -> bool {
    let pairs: Vec<(&str, &str)> = tags.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    is_active_military_range(&pairs)
}

/// The building itself is power infrastructure, rather than hosting a generator.
pub fn is_power_building<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> bool {
    matches!(tag("power"), Some("plant" | "substation"))
}

/// Railway yard area (`railway=yard`): emits as a rail-yard facility.
/// `landuse=railway` alone is the railway corridor (tracks, sidings, station
/// complexes), not a yard, so it never matches. Track ways never reach this
/// predicate (they route Railway first).
pub fn is_railway_yard<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> bool {
    tag("railway") == Some("yard")
}

fn is_inactive_power_value(value: &str) -> bool {
    matches!(value, "plant" | "substation" | "generator" | "transformer")
}

fn is_inactive_landuse_value(value: &str) -> bool {
    matches!(value, "quarry" | "industrial" | "landfill")
}

fn is_inactive_man_made_value(value: &str) -> bool {
    matches!(value, "works" | "wastewater_plant")
}

/// True when an active primary tag names a non-industrial use (such as housing, retail or a park),
/// so a `was:`/`former:`/`historic:` industrial tag cannot turn it into an inactive industrial site.
fn has_contradicting_active_use<'a>(tag: &impl Fn(&str) -> Option<&'a str>) -> bool {
    tag("landuse").is_some_and(|lu| {
        !matches!(
            lu,
            "industrial" | "quarry" | "farmyard" | "landfill" | "port" | "harbour"
        )
    }) || tag("leisure").is_some()
        || super::is_functional_area(tag)
}

pub fn is_power_or_inactive_industry<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> bool {
    if tag("power").is_some_and(is_inactive_power_value)
        || [
            "disused:power",
            "abandoned:power",
            "razed:power",
            "demolished:power",
            "construction:power",
            "proposed:power",
        ]
        .iter()
        .any(|key| tag(key).is_some_and(is_inactive_power_value))
    {
        return true;
    }
    if has_contradicting_active_use(&tag) {
        return false;
    }
    if [
        "disused:landuse",
        "abandoned:landuse",
        "historic:landuse",
        "razed:landuse",
        "demolished:landuse",
        "construction:landuse",
        "proposed:landuse",
    ]
    .iter()
    .any(|key| tag(key).is_some_and(is_inactive_landuse_value))
    {
        return true;
    }
    // Buildings inside an active plant must not become tiny inactive industrial polygons that
    // intercept the enclosing site's register point.
    if super::has_a_building(&tag) {
        return false;
    }
    ["was:power", "former:power"]
        .iter()
        .any(|key| tag(key).is_some_and(is_inactive_power_value))
        || ["was:landuse", "former:landuse"]
            .iter()
            .any(|key| tag(key).is_some_and(is_inactive_landuse_value))
        || [
            "disused:man_made",
            "abandoned:man_made",
            "razed:man_made",
            "demolished:man_made",
        ]
        .iter()
        .any(|key| tag(key).is_some_and(is_inactive_man_made_value))
        || [
            "disused:industrial",
            "abandoned:industrial",
            "razed:industrial",
            "demolished:industrial",
        ]
        .iter()
        .any(|key| tag(key).is_some_and(truthy_tag))
}

fn silences_industrial_site(tags: &Tags, key: &str, value: &str) -> bool {
    if !truthy_tag(value) {
        return false;
    }
    let tag = |k: &str| tags.get(k).map(String::as_str);
    let Some((prefix, feature)) = key.split_once(':') else {
        // Bare current-state lifecycle keys silence; bare `former`/`was` carry old names and bare
        // `historic` marks heritage-listed operating works (quarries keep historic=yes as inactive).
        return matches!(
            key,
            "disused"
                | "abandoned"
                | "razed"
                | "demolished"
                | "construction"
                | "proposed"
                | "ruins"
        ) || (key == "historic" && tag("landuse") == Some("quarry"));
    };
    let current_state = matches!(
        prefix,
        "disused" | "abandoned" | "razed" | "demolished" | "construction" | "proposed"
    );
    let past_state = matches!(prefix, "was" | "former" | "historic" | "ruins");
    if !current_state && !past_state {
        return false;
    }
    // What a place was says nothing of what is mapped there now: a solar farm on a former
    // landfill, a works on a former power station and a depot on former industrial land run.
    // Bare industrial land that was a power station is its closed site (21 of 24 such sites in
    // the 2024 planet).
    let gone = current_state
        || (tag(feature).is_none()
            && tag("industrial").is_none()
            && tag("landuse").is_none_or(|land| land == "industrial")
            && !tag("power").is_some_and(is_inactive_power_value)
            && !tag("man_made").is_some_and(is_inactive_man_made_value));
    match feature {
        "power" => gone && is_inactive_power_value(value),
        "landuse" => gone && is_inactive_landuse_value(value),
        "man_made" => gone && is_inactive_man_made_value(value),
        "industrial" => {
            current_state
                && tag("industrial").is_none()
                && tag("man_made") != Some("works")
                && tag("power") != Some("plant")
        }
        "quarry" => current_state,
        _ => false,
    }
}

pub fn industrial_class(tags: &Tags) -> Option<u8> {
    let tag = |key: &str| tags.get(key).map(String::as_str);
    if tags
        .iter()
        .any(|(key, value)| silences_industrial_site(tags, key, value))
    {
        return Some(12); // inactive facility, retained for audit, no emission
    }
    match tag("power") {
        Some("substation") => return Some(14),
        Some("transformer") => return Some(15),
        _ => {}
    }
    if tag("power") == Some("plant")
        && tag("plant:source").is_some_and(|v| v.split(';').all(|s| s.trim() == "wind"))
    {
        return Some(11); // enclosing site, individual turbines own the emission
    }
    if tag("plant:source") == Some("solar")
        || (tag("power") != Some("plant") && tag("generator:source") == Some("solar"))
    {
        return Some(13);
    }
    if is_active_military_range_map(tags) {
        return Some(physics::emission::industrial::SOURCE_MILITARY_RANGE);
    }
    None
}

/// One `sport` token in the engine's spelling (lowercase, `-`/space as `_`),
/// matching `noise-compute::emission::leisure::motorsport_subtype`.
fn normalized_sport_token(token: &str) -> String {
    token.trim().to_ascii_lowercase().replace(['-', ' '], "_")
}

/// True for every `sport` token the engine subtypes as motorsport — the same
/// list as `motorsport_subtype` (osm-extract must not depend on noise-compute,
/// so the list is shared by convention): circuit, motocross, kart, speedway,
/// trial and untyped motor variants, plus radio-controlled (the engine
/// silences those rows; area law would invent a generic leisure source).
fn is_motorsport_token(token: &str) -> bool {
    matches!(
        token,
        "autocross"
            | "rallycross"
            | "car_racing"
            | "formula_one"
            | "road_racing"
            | "drifting"
            | "stockcar"
            | "auto_racing"
            | "stock_car_racing"
            | "drag_racing"
            | "motocross"
            | "supermoto"
            | "enduro"
            | "karting"
            | "kart"
            | "go_kart"
            | "speedway"
            | "trial"
            | "motor"
            | "motorsport"
            | "motor_sports"
            | "motorcycle"
            | "rc_car"
            | "rc_racing"
            | "radiocontrol"
            | "radio_control"
    )
}

pub fn special_leisure_class<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> Option<u8> {
    let sports: Vec<_> = tag("sport")
        .unwrap_or("")
        .split(';')
        .map(normalized_sport_token)
        .collect();
    if tag("leisure") == Some("shooting_ground") || sports.iter().any(|sport| sport == "shooting") {
        Some(11)
    } else if tag("highway") == Some("raceway")
        || sports.iter().any(|sport| is_motorsport_token(sport))
    {
        Some(10)
    } else {
        None
    }
}

pub fn is_leisure_line<'a>(tag: impl Fn(&str) -> Option<&'a str>, closed: bool) -> bool {
    tag("area") != Some("yes")
        && (tag("highway") == Some("raceway")
            || (tag("leisure") == Some("track")
                && (!closed || special_leisure_class(&tag) == Some(10))))
}

pub fn is_special_leisure<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> bool {
    special_leisure_class(tag).is_some()
}

/// Node features whose exact shared-node membership defines road/track attachment.
/// Preserve the complete crossing/sign family, including national whistle board codes.
pub fn transport_point_tags<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Tags> {
    let mut kept = Tags::new();
    let mut relevant = false;
    for (key, value) in tags {
        relevant |= (key == "highway" && value == "traffic_signals")
            || (key == "crossing" && matches!(value, "traffic_signals" | "signals"))
            || (key == "crossing:signals" && value == "yes")
            || (key == "railway" && value == "level_crossing")
            || key.starts_with("railway:signal:whistle");
        if matches!(
            key,
            "highway" | "railway" | "crossing" | "direction" | "name" | "ref"
        ) || key.starts_with("crossing:")
            || key.starts_with("traffic_signals")
            || key.starts_with("railway:signal:")
        {
            kept.insert(key.to_owned(), value.to_owned());
        }
    }
    relevant.then_some(kept)
}

/// A plant outline is never an individual turbine, even if generator tags are copied onto it.
pub fn is_turbine<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> bool {
    tag("power") != Some("plant")
        && (tag("generator:source") == Some("wind") || tag("man_made") == Some("wind_turbine"))
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
