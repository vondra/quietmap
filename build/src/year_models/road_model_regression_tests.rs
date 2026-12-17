//! Tests for `road_model_regression`.

use super::*;

/// y = 1 + 2 x exactly on three rows, a fourth row's weight pulls nothing off the line; an
/// unused column takes zero, a duplicated one is singular.
#[test]
fn weighted_least_squares_recovers_a_line_and_refuses_a_singular_design() {
    let mut equations = NormalEquations::new(3);
    for (x, weight) in [(0.0, 1.0), (1.0, 2.0), (3.0, 0.5), (4.0, 7.0)] {
        equations.add(&[1.0, x, 0.0], 1.0 + 2.0 * x, weight);
    }
    let solution = equations.solve().unwrap();
    assert!((solution[0] - 1.0).abs() < 1e-12 && (solution[1] - 2.0).abs() < 1e-12);
    assert_eq!(solution[2], 0.0);
    let mut duplicate = NormalEquations::new(2);
    for x in [1.0, 2.0, 3.0] {
        duplicate.add(&[x, x], x, 1.0);
    }
    assert!(duplicate.solve().is_none());
}

/// Weighted fit by hand: rows (x, y, w) = (0, 0, 1), (1, 3, 1), (2, 2, 2). Normal equations
/// [4 5; 5 9] b = [7 11]: b = (8/11, 9/11).
#[test]
fn a_weighted_fit_matches_its_hand_solved_normal_equations() {
    let mut equations = NormalEquations::new(2);
    for (x, y, w) in [(0.0, 0.0, 1.0), (1.0, 3.0, 1.0), (2.0, 2.0, 2.0)] {
        equations.add(&[1.0, x], y, w);
    }
    let b = equations.solve().unwrap();
    assert!((b[0] - 8.0 / 11.0).abs() < 1e-12, "{b:?}");
    assert!((b[1] - 9.0 / 11.0).abs() < 1e-12, "{b:?}");
    let mut part = NormalEquations::new(2);
    part.add(&[1.0, 2.0], 2.0, 2.0);
    let rest = equations.without(&part).solve().unwrap();
    assert!(
        (rest[0]).abs() < 1e-12 && (rest[1] - 3.0).abs() < 1e-12,
        "{rest:?}"
    );
    assert_eq!(equations.indicator_mean(0), Some(7.0 / 4.0));
}

/// A country of 500 rows weighs as much as one of 5,000; one of 499 rows weighs nothing;
/// within a country a row weighs by its length.
#[test]
fn every_country_weighs_alike_and_a_thin_one_not_at_all() {
    let mut rows = vec![(*b"CZ", 2.0); 500];
    rows.extend(vec![(*b"US", 1.0); 5_000]);
    rows.extend(vec![(*b"LU", 1.0); 499]);
    rows[0].1 = 32.0;
    let weights = country_weights(&rows);
    let sum = |range: std::ops::Range<usize>| weights[range].iter().sum::<f64>();
    assert!((sum(0..500) - 1.0).abs() < 1e-12 && (sum(500..5_500) - 1.0).abs() < 1e-12);
    assert_eq!(sum(5_500..5_999), 0.0);
    assert!((weights[0] / weights[1] - 16.0).abs() < 1e-12);
}

#[test]
fn the_weighted_quantile_is_the_value_reaching_its_share_of_the_weight() {
    let values = [(10.0, 1.0), (30.0, 1.0), (20.0, 8.0)];
    assert_eq!(weighted_quantile(&values, 0.9), Some(20.0));
    assert_eq!(weighted_quantile(&values, 0.95), Some(30.0));
    assert_eq!(weighted_quantile(&values, 0.05), Some(10.0));
    assert_eq!(weighted_quantile(&[], 0.5), None);
}
