//! Tests for `nodes`.

use super::*;

#[test]
fn shooting_subtypes_survive_node_admission() {
    let tags = [
        ("sport", "shooting"),
        ("shooting", "paintball"),
        ("shooting:range", "indoor"),
    ];
    assert_eq!(
        node_settlement_kind(tags.into_iter()),
        Some(FeatureType::Leisure)
    );
    let kept = extract_node_settlement_tags(tags.into_iter());
    assert_eq!(kept.get("shooting").map(String::as_str), Some("paintball"));
    assert_eq!(
        kept.get("shooting:range").map(String::as_str),
        Some("indoor")
    );
    // Military firing range nodes co-tagged sport=shooting must never emit 20,000 civilian shots.
    assert_eq!(
        node_settlement_kind([("military", "range"), ("sport", "shooting")].into_iter()),
        None
    );
    assert_eq!(
        node_settlement_kind([("was:military", "range"), ("sport", "shooting")].into_iter()),
        None
    );
}

/// A car park NODE carries no area, so it must stay the function POI it
/// always was: it types the `building=yes` it sits in (a garage), and it
/// never becomes an open-air source with an invented reference footprint.
#[test]
fn a_parking_node_is_a_join_poi_not_an_open_air_source() {
    let kind = |tags: &[(&str, &str)]| node_settlement_kind(tags.iter().copied());
    assert!(matches!(
        kind(&[("amenity", "parking")]),
        Some(FeatureType::Poi)
    ));
    assert!(matches!(
        kind(&[("amenity", "parking"), ("parking", "surface")]),
        Some(FeatureType::Poi)
    ));
    // A leisure node with a real default footprint still routes as a source.
    assert!(matches!(
        kind(&[("leisure", "playground")]),
        Some(FeatureType::Leisure)
    ));
}
