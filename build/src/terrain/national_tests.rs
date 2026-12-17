//! Tests for `national`.

use super::*;

/// A valid block within a missing border: its edge nodes weigh nothing, the weight grows by
/// 1/256 a node inwards to the full weight past 257 nodes, and a void feathers alike.
#[test]
fn a_model_fades_in_from_its_edges_and_voids() {
    let (rows, columns) = (600, 600);
    let mut valid = vec![true; rows * columns];
    for row in 0..rows {
        for column in 0..columns {
            if row < 10 || column < 10 || row >= 590 || column >= 590 {
                valid[row * columns + column] = false;
            }
        }
    }
    valid[100 * columns + 100] = false;
    let distance = distances_to_missing(&valid, rows, columns, SQRT_2);
    let weight = |row: usize, column: usize| weight_code(distance[row * columns + column]);
    assert_eq!(weight(5, 5), 0);
    assert_eq!(weight(10, 400), 0);
    assert_eq!(weight(11, 400), 1);
    assert_eq!(weight(138, 400), 128);
    assert_eq!(weight(100, 101), 0);
    assert_eq!(weight(300, 300), 255);
}
