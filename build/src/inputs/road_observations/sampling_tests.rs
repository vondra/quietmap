//! Tests for `sampling`.

use super::*;
use crate::roads::observation::{CountBasis, TimeBasis};

fn row(input_id: &str, road_class_mask: u16) -> Observation {
    Observation {
        identity: "1".into(),
        input_id: input_id.into(),
        source_id: 20,
        source_rank: 1,
        measured: true,
        country: u16::from_le_bytes(*b"CZ"),
        observed_start: "2020-01-01".into(),
        observed_end: "2020-12-31".into(),
        count_basis: CountBasis::BothDirections,
        time_basis: TimeBasis::AnnualDaily,
        direction: 0,
        reference: String::new(),
        geometry: Vec::new(),
        road_class_mask,
        search_radius_m: 0.0,
        reference_required: false,
        vehicle_groups: Vec::new(),
        vehicle_classes: [None; 4],
        total: Some(1_000.0),
        estimated_classes: 15,
        daily_factor: 1.0,
        target: Default::default(),
        sample: Default::default(),
    }
}

fn declarations(json: &str) -> Vec<Declaration> {
    serde_json::from_str(json).unwrap()
}

/// Czechia's census counts every class II road and some class III roads; a count of a
/// publisher nobody declared, a second declaration and one without its document are refused.
#[test]
fn every_count_takes_its_publishers_declared_design() {
    let declared = declarations(
        r#"[{"inputs":["census"],"design":"whole-network",
            "exceptions":[{"road_class_mask":24,"design":"selected-sites"}],
            "citation":"https://example.org/census","statement":"some class III roads","stated":true},
          {"inputs":["city"],"design":"selected-sites","citation":"https://example.org/city",
            "statement":"assumed: a city's counted streets","stated":false}]"#,
    );
    let mut rows = vec![row("census", 28), row("census", 24), row("city", 4)];
    apply(&declared, &mut rows).unwrap();
    let designs: Vec<SamplingDesign> = rows.iter().map(|r| r.sample.design).collect();
    assert_eq!(
        designs,
        [
            SamplingDesign::WholeNetwork,
            SamplingDesign::SelectedSites,
            SamplingDesign::SelectedSites
        ]
    );
    assert!(apply(&declared, &mut [row("survey", 4)]).is_err());
    let twice = declarations(
        r#"[{"inputs":["census"],"design":"whole-network","citation":"https://a.org","statement":"s","stated":true},
          {"inputs":["census"],"design":"random-sample","citation":"https://b.org","statement":"s","stated":true}]"#,
    );
    assert!(apply(&twice, &mut [row("census", 4)]).is_err());
    let uncited = declarations(
        r#"[{"inputs":["census"],"design":"whole-network","citation":"","statement":"s","stated":true}]"#,
    );
    assert!(apply(&uncited, &mut [row("census", 4)]).is_err());
}

/// Both years' committed recipes parse, and every converter's publisher declares its design.
#[test]
fn every_committed_count_publisher_declares_its_sampling_design() {
    for year in ["2024", "2026"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../years/tables/{year}/road-conversion.json"));
        let recipe: super::super::Recipe =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        apply(&recipe.sampling, &mut []).unwrap();
        for object in &recipe.objects {
            let input = object.input_id();
            assert!(
                recipe.sampling.iter().any(|d| d.inputs.contains(input)),
                "{year}: {input}"
            );
        }
    }
}

/// Great Britain's major roads (motorways and A roads: masks 3, 7, 14) are whole-network
/// estimates, while its minor roads (B roads mask 28 and C/unclassified mask 1008) are a
/// random sample so the model fit admits them regardless of class coverage.
#[test]
fn great_britains_minor_roads_are_declared_a_random_sample() {
    for year in ["2024", "2026"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../years/tables/{year}/road-conversion.json"));
        let recipe: super::super::Recipe =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut rows = vec![
            row("gb-dft-aadf-by-count-point", 3),
            row("gb-dft-aadf-by-count-point", 7),
            row("gb-dft-aadf-by-count-point", 14),
            row("gb-dft-aadf-by-count-point", 28),
            row("gb-dft-aadf-by-count-point", 1008),
        ];
        apply(&recipe.sampling, &mut rows).unwrap();
        let designs: Vec<SamplingDesign> = rows.iter().map(|r| r.sample.design).collect();
        assert_eq!(
            designs,
            [
                SamplingDesign::WholeNetwork,
                SamplingDesign::WholeNetwork,
                SamplingDesign::WholeNetwork,
                SamplingDesign::RandomSample,
                SamplingDesign::RandomSample,
            ],
            "{year}: GB DfT major vs minor sampling design"
        );
    }
}
