//! Tests for `calibration`.

#[test]
fn splitting_a_measured_section_does_not_change_its_weight() {
    let whole = super::weighted_median(&mut [(100.0, 10.0), (300.0, 20.0)]);
    let split = super::weighted_median(&mut [(100.0, 10.0), (300.0, 10.0), (300.0, 10.0)]);
    assert_eq!(whole, Some(300.0));
    assert_eq!(whole, split);
}
