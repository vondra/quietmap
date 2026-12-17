//! Tests for `osm_regions`.

use super::*;

#[test]
fn cgaz_identity_and_disputed_land_survive_conversion() {
    let identities = CountryIdentities {
        rows: vec![CountryIdentity {
            group: "ABC".into(),
            country: "XY".into(),
            continent: 1,
        }],
    };
    let mut source = serde_json::json!({"features":[{"properties":{"shapeGroup":"ABC"},"geometry":{"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]]]}}]});
    let converted = convert_features(&source, &identities).unwrap();
    assert_eq!(converted.regions[0].country.as_deref(), Some("XY"));
    let mut repeated = source.clone();
    repeated["features"]
        .as_array_mut()
        .unwrap()
        .push(source["features"][0].clone());
    assert!(convert_features(&repeated, &identities).is_err());
    source["features"][0]["properties"]["shapeGroup"] = "999".into();
    let disputed = convert_features(&source, &identities).unwrap();
    assert!(disputed.regions[0].disputed);
    assert!(disputed.regions[0].country.is_none());
    source["features"][0]["properties"]["shapeGroup"] = "MISSING".into();
    assert!(convert_features(&source, &identities).is_err());
}
