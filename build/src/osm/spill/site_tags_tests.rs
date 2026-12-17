//! Tests for `site_tags`.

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
