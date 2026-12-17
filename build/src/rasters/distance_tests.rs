//! Tests for `distance`.

#[test]
fn diagonal_distance_is_euclidean_and_outside_counts_as_missing() {
    let mut valid = vec![true; 49];
    valid[2 * 7 + 2] = false;
    let distances = super::to_missing(&valid, 7, 7);
    assert_eq!(distances[3 * 7 + 3], 2.0_f64.sqrt());
    assert_eq!(distances[0], 1.0);
    assert_eq!(distances[2 * 7 + 2], 0.0);
    let inside = super::to_missing_inside(&valid, 7, 7);
    assert_eq!(inside[0], 8.0_f64.sqrt());
    assert!(super::to_missing_inside(&[true; 49], 7, 7)[24] >= 14.0);
}
