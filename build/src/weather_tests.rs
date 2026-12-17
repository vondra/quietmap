//! Exact climatology rounding, validation and opt-in comparison with frozen meteorology windows.

use super::*;
use crate::inputs::era5::numpy::Array;

#[test]
fn probabilities_use_ties_even_and_absorption_keeps_the_published_f32_rounding() {
    let mut statistics = era5::Statistics {
        counts: Array::floats(vec![1, 3], &[200.0; 3]),
        favourable: Array::floats(vec![1, 3, 16], &[49.0; 48]),
        means: Array::floats(
            vec![1, 3, 8],
            &(0..24)
                .map(|index| index as f64 + 0.123456789)
                .collect::<Vec<_>>(),
        ),
    };
    let node = Node::from_statistics(&statistics, 0).unwrap();
    assert_eq!(node.percent, [[24; 16]; 3]);
    assert_eq!(node.means[1][0], 8.123456789f64 as f32);
    assert_eq!(
        node.native().alpha_db_per_km[0],
        (12.0 * f64::from(0.123456789f64 as f32)
            + 4.0 * f64::from(8.123456789f64 as f32)
            + 8.0 * f64::from(16.123456789f64 as f32))
            / 24.0
    );
    statistics.favourable = Array::floats(vec![1, 3, 16], &[51.0; 48]);
    assert_eq!(
        Node::from_statistics(&statistics, 0).unwrap().percent,
        [[26; 16]; 3]
    );
    statistics.counts = Array::floats(vec![1, 3], &[0.0; 3]);
    assert!(Node::from_statistics(&statistics, 0).is_err());
    statistics.counts = Array::floats(vec![1, 3], &[50.0; 3]);
    assert!(Node::from_statistics(&statistics, 0).is_err());
    statistics.counts = Array::floats(vec![1, 3], &[200.0; 3]);
    statistics.means = Array::floats(vec![1, 3, 8], &[f64::NAN; 24]);
    assert!(Node::from_statistics(&statistics, 0).is_err());
}
