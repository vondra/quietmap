//! Tests for `matching_streets`.

use super::*;
#[test]
fn an_excluded_motorway_still_owns_its_counter() {
    let mut row = super::super::tests::observation();
    row.geometry = vec![vec![[0.0, 0.0]]];
    row.road_class_mask = 1 << 5;
    row.target.street_assignment = Some(super::super::observation_target::StreetAssignment {
        candidate_classes: 33,
        point_band_m: 15.0,
        line_near_m: 28.0,
        street_hint: "".into(),
    });
    let selected = selected(
        &row,
        vec![
            Street {
                name: "side street".into(),
                class: 5,
                distance: 1.0,
            },
            Street {
                name: "motorway".into(),
                class: 0,
                distance: 5.0,
            },
        ],
    );
    assert!(selected.contains("motorway"));
    assert!(!selected.contains("side street"));
}
