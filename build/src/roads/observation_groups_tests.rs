//! Tests for `observation_groups`.

use super::*;
#[test]
fn a_group_keeps_its_total_and_measured_zero_without_double_counting_unknown_trucks() {
    let groups = [VehicleGroup {
        classes: 6,
        count: 30.0,
    }];
    let mut counts = [Some(70.0), None, None, Some(0.0)];
    assert_eq!(
        fill(&groups, &mut counts, [0.7, 0.1, 0.2, 0.01], |n| n).unwrap(),
        6
    );
    assert_eq!(counts, [Some(70.0), Some(10.0), Some(20.0), Some(0.0)]);
    let mut known = [Some(70.0), Some(0.0), None, None];
    assert_eq!(
        fill(&groups, &mut known, [0.7, 0.1, 0.2, 0.01], |n| n).unwrap(),
        4
    );
    assert_eq!(known[2], Some(30.0));
    assert!(
        validate(&[
            VehicleGroup {
                classes: 6,
                count: 30.0
            },
            VehicleGroup {
                classes: 3,
                count: 20.0
            }
        ])
        .is_err()
    );
}
