//! Tests for `model_nodes`.

use super::*;
#[test]
fn lifecycle_nodes_survive_and_wind_plants_are_not_turbines() {
    let point = prepare(1, 50., 14., [("disused:power", "substation")].into_iter()).unwrap();
    assert!(point.power.is_some());
    assert!(
        prepare(
            1,
            50.,
            14.,
            [("power", "generator"), ("generator:source", "wind")].into_iter()
        )
        .is_none()
    );
}
#[test]
fn unstaged_plant_and_generator_nodes_are_not_industrial_evidence() {
    // A plant/generator node without a staged power class has no
    // footprint, so emitting it would invent a generic 10,000 m² factory
    // on top of the plant polygon (or on nothing). The polygon owns
    // power emission; the node carries no area law input.
    for pairs in [
        vec![("power", "plant"), ("plant:source", "gas")],
        vec![("power", "generator"), ("generator:source", "gas")],
        vec![("power", "generator"), ("generator:source", "coal")],
        // A copied generator tag stages nothing: still no footprint.
        vec![("power", "plant"), ("generator:source", "wind")],
    ] {
        assert!(
            prepare(1, 50., 14., pairs.iter().copied()).is_none(),
            "unstaged power node must not emit: {pairs:?}"
        );
    }
    // Staged power nodes stay: sole-wind outlines and inactive sites are
    // retained silent, solar units emit per-MW, substations per-MVA.
    for pairs in [
        vec![("power", "plant"), ("plant:source", "wind")],
        vec![("power", "generator"), ("generator:source", "solar")],
        vec![("power", "substation")],
        vec![("disused:power", "substation")],
    ] {
        let point = prepare(1, 50., 14., pairs.iter().copied()).unwrap();
        assert!(point.power.is_some(), "staged power node lost: {pairs:?}");
    }
}
