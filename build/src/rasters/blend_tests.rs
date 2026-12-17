//! Tests for `blend`.

#[test]
fn even_box_matches_nearest_edges_and_selection_stays_continuous() {
    let mut values = vec![0.0, 0.0, 1.0, 1.0];
    super::box_mean(&mut values, 1, 4, 2);
    assert_eq!(values, [0.0, 0.0, 0.5, 1.0]);
    let values: Vec<_> = [31.99, 32.0, 32.01]
        .into_iter()
        .map(|height| {
            let mut base = [0.0];
            super::apply(&mut base, &[height], &[129.0], 1, 1, 256);
            base[0]
        })
        .collect();
    assert!(values.windows(2).all(|v| v[1] > v[0] && v[1] - v[0] < 0.02));
}
