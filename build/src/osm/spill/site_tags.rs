//! Industrial and power tag values used by the common extracted-site format.

use super::*;

pub(super) fn site_type_from_tags(tags: &Tags) -> u8 {
    let tag = |key: &str| tags.get(key).map(String::as_str);
    // A mapped facility describes its activity more precisely than its land use.
    match (tag("man_made"), tag("railway"), tag("landuse")) {
        (Some("wastewater_plant"), _, _) => physics::emission::industrial::SOURCE_WASTEWATER,
        (Some("works"), _, _) => 3,
        (_, Some("yard"), _) => 5,
        (_, _, Some("quarry")) => 1,
        (_, _, Some("farmyard")) => 2,
        _ => 0,
    }
}

/// Classify industrial site subtype from OSM power, `industrial=*`, `product=*` and campus tags.
/// Values: 0 unknown (93 dB) · 1 warehouse (86) · 2 factory (95) · 3 mine (99) ·
/// 4 chemical (90) · 5 cement (100) · 6 metal (100) · 7 food (88) · 8 wood (90) ·
/// 9 waste (93) · 10 farm (70) · 11 office (60) · 12 port (92) · 13 power (register-gated).
pub(super) fn site_subtype_from_tags(tags: &Tags) -> u8 {
    // Check industrial=* tag (most specific)
    if let Some(ind) = tags.get("industrial") {
        match ind.as_str() {
            "warehouse" | "depot" | "logistics" => return 1,
            "factory" | "manufacturing" => return 2,
            "mine" | "quarry" | "open_pit" => return physics::emission::industrial::SUBTYPE_MINE,
            "oil" | "chemical" | "refinery" | "gas" => return 4,
            "cement" | "glass" | "brickyard" | "ceramics" => return 5,
            "steelmaking" | "steelworks" | "smelting" | "foundry" | "metal" | "aluminium"
            | "iron" => return 6,
            "brewery" | "winery" | "distillery" | "bakery" | "food" | "slaughterhouse"
            | "sugar" => return 7,
            "sawmill" | "timber" | "lumber" | "paper" | "pulp" | "woodworking" | "wood"
            | "furniture" | "carpentry" => return 8,
            "scrap_yard" | "recycling" | "waste" | "waste_processing" | "landfill" => return 9,
            "farm" | "agriculture" | "horticulture" | "greenhouse" => return 10,
            "office" | "research" | "laboratory" => return 11,
            "port" | "shipyard" | "boatyard" | "dock" => {
                return physics::emission::industrial::SUBTYPE_PORT;
            }
            "power" | "energy" | "electricity" | "heating_station" => {
                return physics::emission::industrial::SUBTYPE_POWER;
            }
            _ => {}
        }
    }
    // A power plant or generator site takes SUBTYPE_POWER before product=* and man_made=works, so
    // it stays open to power registers; a site whose industrial=* names its sector keeps that
    // sector, as a steelworks with its own generator is still a steelworks.
    if matches!(
        tags.get("power").map(String::as_str),
        Some("plant" | "generator")
    ) || tags.contains_key("plant:source")
        || tags.contains_key("generator:source")
    {
        return physics::emission::industrial::SUBTYPE_POWER;
    }
    // Check product=* tag
    if let Some(prod) = tags.get("product") {
        let p = prod.to_lowercase();
        if p.contains("cement")
            || p.contains("concrete")
            || p.contains("brick")
            || p.contains("glass")
            || p.contains("ceramic")
            || p.contains("tile")
        {
            return 5;
        }
        if p.contains("steel")
            || p.contains("iron")
            || p.contains("alumin")
            || p.contains("copper")
            || p.contains("metal")
            || p.contains("zinc")
        {
            return 6;
        }
        if p.contains("chemical")
            || p.contains("petrol")
            || p.contains("oil")
            || p.contains("fuel")
            || p.contains("plastic")
            || p.contains("fertiliz")
        {
            return 4;
        }
        if p.contains("food")
            || p.contains("sugar")
            || p.contains("beer")
            || p.contains("wine")
            || p.contains("flour")
            || p.contains("dairy")
            || p.contains("meat")
        {
            return 7;
        }
        if p.contains("wood")
            || p.contains("paper")
            || p.contains("timber")
            || p.contains("lumber")
            || p.contains("pulp")
        {
            return 8;
        }
        if p.contains("electricity") {
            return physics::emission::industrial::SUBTYPE_POWER;
        }
    }
    // NOTE: wastewater_plant intentionally NOT classified — it has a dedicated
    // source_type=4 profile (89 dB, 24/7) which is more accurate than waste subtype=9 (93 dB).
    if let Some(mm) = tags.get("man_made")
        && mm.as_str() == "works"
    {
        return 2;
    }
    if let Some(lu) = tags.get("landuse") {
        match lu.as_str() {
            "farmyard" | "farmland" => return 10,
            "quarry" => return 3,
            _ => {}
        }
    }
    // `office=company` and its kin name the firm on its own works' outline (a sugar mill, a tractor plant), so
    // only a research office says the site is quiet work.
    if tags.get("office").is_some_and(|v| v == "research")
        || matches!(
            tags.get("amenity").map(String::as_str),
            Some(
                "research_institute" | "university" | "college" | "school" | "hospital" | "clinic"
            )
        )
        || matches!(
            tags.get("healthcare").map(String::as_str),
            Some("hospital" | "clinic" | "doctor" | "centre" | "rehabilitation" | "hospice")
        )
        || matches!(
            tags.get("military").map(String::as_str),
            Some("office" | "barracks")
        )
    {
        return 11;
    }
    0 // unknown — will use default 93 dB
}

/// OSM canonical form is a bare number or "N m" (metres). Strip at most ONE
/// metre suffix — `trim_end_matches` would strip repeatedly and turn
/// "2000mm" into 2000 metres; unsupported units now fail the parse and fall
/// back to the caller's default instead of misparsing.
pub(super) fn parse_height(val: &str) -> Option<f32> {
    let val = val.trim_end();
    val.strip_suffix('m').unwrap_or(val).trim_end().parse().ok()
}

/// A generator's rated kW from `generator:output:electricity`; 0 when unknown, as is a number
/// without a unit (2 on one wind turbine is megawatts, 2000 on the next kilowatts).
pub(super) fn parse_power_kw(val: Option<&str>) -> f32 {
    let v = val.unwrap_or("0");
    if let Some(mw) = v.strip_suffix(" MW").or_else(|| v.strip_suffix("MW")) {
        mw.parse::<f32>().unwrap_or(0.0) * 1000.0
    } else if let Some(kw) = v.strip_suffix(" kW").or_else(|| v.strip_suffix("kW")) {
        kw.parse::<f32>().unwrap_or(0.0)
    } else if let Some(w) = v.strip_suffix(" W").or_else(|| v.strip_suffix("W")) {
        w.parse::<f32>().unwrap_or(0.0) / 1000.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::osm::classify::{FeatureType, extract_tags};

    #[test]
    fn extracted_tags_assign_power_and_office_subtypes_without_overbroad_matches() {
        for extra in [
            ("office", "research"),
            ("amenity", "research_institute"),
            ("healthcare", "hospital"),
            ("military", "office"),
            ("military", "barracks"),
        ] {
            let kept = extract_tags(
                [("landuse", "industrial"), extra].into_iter(),
                &FeatureType::Industrial,
            );
            assert_eq!(site_subtype_from_tags(&kept), 11, "{extra:?}");
            assert_eq!(
                physics::emission::industrial::subtype_profile(11)
                    .unwrap()
                    .base_lw_dba,
                60.0
            );
        }
        // Military bases, medical laboratories, data centres and a firm's works named by `office=*` must not drop
        // to the 60 dB office profile.
        for extra in [
            ("military", "base"),
            ("healthcare", "laboratory"),
            ("telecom", "data_center"),
            ("office", "company"),
            ("office", "government"),
            ("office", "yes"),
        ] {
            let kept = extract_tags(
                [("landuse", "industrial"), extra].into_iter(),
                &FeatureType::Industrial,
            );
            assert_eq!(site_subtype_from_tags(&kept), 0, "{extra:?}");
        }
        // Explicit power plants and generators take SUBTYPE_POWER even alongside man_made=works.
        for pairs in [
            vec![
                ("landuse", "industrial"),
                ("power", "plant"),
                ("man_made", "works"),
            ],
            vec![("power", "generator"), ("generator:source", "gas")],
            vec![("landuse", "industrial"), ("industrial", "heating_station")],
            vec![("landuse", "industrial"), ("product", "electricity")],
        ] {
            let kept = extract_tags(pairs.iter().copied(), &FeatureType::Industrial);
            assert_eq!(
                site_subtype_from_tags(&kept),
                physics::emission::industrial::SUBTYPE_POWER,
                "{pairs:?}"
            );
        }
        // A sector named by industrial=* outlives a generator tag on the same site.
        let steelworks_with_generator = extract_tags(
            [
                ("landuse", "industrial"),
                ("industrial", "steelworks"),
                ("generator:source", "gas"),
            ]
            .into_iter(),
            &FeatureType::Industrial,
        );
        assert_eq!(site_subtype_from_tags(&steelworks_with_generator), 6);
        // A landfill keeps the generic site's quiet night: nothing measured says it works then.
        let landfill = extract_tags(
            [("landuse", "landfill")].into_iter(),
            &FeatureType::Industrial,
        );
        assert_eq!(site_subtype_from_tags(&landfill), 0);
        assert_eq!(
            ["2 MW", "2000 kW", "2000000 W", "2", "2000", "yes"].map(|v| parse_power_kw(Some(v))),
            [2000.0, 2000.0, 2000.0, 0.0, 0.0, 0.0]
        );
        let steelworks = extract_tags(
            [("landuse", "industrial"), ("industrial", "steelworks")].into_iter(),
            &FeatureType::Industrial,
        );
        assert_eq!(site_subtype_from_tags(&steelworks), 6);
    }
}
