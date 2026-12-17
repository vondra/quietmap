//! Tests for `config`.

use super::*;
use serde_json::{Value, json};

fn manifest() -> Value {
    let bands = [
        "coverage",
        "ground-height",
        "hardness",
        "tree-cover",
        "tree-height",
    ];
    let sources: Vec<_> = bands
        .iter()
        .map(|band| {
            json!({
                "input":band,"band":band,"horizontal_crs":"EPSG:4326", "nodata":null,
                "vertical_crs":if *band == "ground-height" {Some(3855)} else {None},
                "priority":0
            })
        })
        .collect();
    let dependencies: Vec<_> = bands.into_iter().chain(["datum", "regions"]).collect();
    let inputs: Vec<_> = dependencies
        .iter()
        .copied()
        .chain(["rasters"])
        .map(|id| {
            json!({
                "id":id,"kind":match id {
                    "rasters" => "rasters", "regions" => "prepare-regions", _ => "raster-mosaic"
                },
                "region":"world","publisher":"Survey","url":"https://example.org/data",
                "observed":{"start":"2000","end":"2000"},"published":null,
                "licence":"CC0","public_ok":true,"description":"Synthetic observation.",
                "depends_on":if id == "rasters" {dependencies.clone()} else {vec![]}
            })
        })
        .collect();
    json!({"year":"2000","built":false,"as_of":"2001-01-01",
        "flows":{"start":"2000-01-01","end":"2001-01-01"},
        "inputs":inputs,"unavailable":[],"rasters":{"sources":sources,
            "runtime":{"gdal_version":"1","proj_version":"1","datum_input":"datum",
                "files":{"proj.db":"0".repeat(64)}}}})
}

#[test]
fn plan_refuses_ignored_fields_duplicate_coverage_and_incomplete_dependencies() {
    let validate = |value| {
        serde_json::from_value::<Manifest>(value)
            .unwrap()
            .validate()
    };
    validate(manifest()).unwrap();
    for (index, field, value) in [
        (0, "feather_nodes", json!(2)),
        (0, "datum_area", json!([0, 0, 1, 1])),
        (0, "datum_horizontal_crs", json!("EPSG:4326")),
        (0, "classes", json!({"1":0})),
        (0, "global_nearest", json!(true)),
        (1, "antimeridian_input", json!("coverage")),
        (2, "classes", json!({"256":0})),
    ] {
        let mut candidate = manifest();
        candidate["rasters"]["sources"][index][field] = value;
        assert!(validate(candidate).unwrap_err().contains("inapplicable"));
    }
    let mut candidate = manifest();
    let mut extra = candidate["rasters"]["sources"][0].clone();
    extra["priority"] = json!(1);
    candidate["rasters"]["sources"]
        .as_array_mut()
        .unwrap()
        .push(extra);
    assert!(validate(candidate).unwrap_err().contains("exactly one"));
    let mut candidate = manifest();
    candidate["inputs"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["depends_on"] = json!([]);
    assert!(
        validate(candidate)
            .unwrap_err()
            .contains("dependencies differ")
    );
}
