//! Tests for `terrain_fine`.

use super::*;

/// A model of `rows` x `columns` fine nodes at (1,000,000 north, 300,000 east): flat at 100 m,
/// a bank of `bank_m` along row 60, missing from column `void_column` on.
fn banked(bank_m: f32, void_column: usize) -> Model {
    let (rows, columns) = (120usize, 160usize);
    let heights = (0..rows * columns)
        .map(|at| match (at / columns, at % columns) {
            (_, column) if column >= void_column => f32::NAN,
            (60, _) => 100.0 + bank_m,
            _ => 100.0,
        })
        .collect();
    Model::new(Raster {
        north_node: 1_000_000,
        west_node: 300_000,
        rows,
        columns,
        heights,
    })
}

/// A raster holding a height beyond its square's tiles towards a neighbour without a raster is
/// refused; with that neighbour's raster, or with nothing beyond, it fits.
#[test]
fn a_model_going_on_into_a_square_without_a_raster_is_refused() {
    let margin = RASTER_MARGIN_NODES as usize;
    let (rows, columns) = (20 + 2 * margin, 30 + 2 * margin);
    let (north_node, west_node) = (1_000_000, 300_000);
    let tiles = [
        north_node - margin as i32,
        west_node + margin as i32,
        north_node - (rows - 1 - margin) as i32,
        west_node + (columns - 1 - margin) as i32,
    ];
    let square = Square { x: 10, y: 20 };
    let raster = |east_margin_m: f32| Raster {
        north_node,
        west_node,
        rows,
        columns,
        // The tiles at 100 m, the margin beyond their east edge at `east_margin_m`, no more.
        heights: (0..rows * columns)
            .map(|at| match (at / columns, at % columns) {
                (row, _) if row < margin || row >= rows - margin => f32::NAN,
                (_, column) if column < margin => f32::NAN,
                (_, column) if column >= columns - margin => east_margin_m,
                _ => 100.0,
            })
            .collect(),
    };
    let east = Square { x: 11, y: 20 };
    let only_east = |other: Square| other == east;
    assert!(check_raster_around(&raster(100.0), tiles, square, |_| false).is_err());
    assert!(check_raster_around(&raster(100.0), tiles, square, only_east).is_ok());
    assert!(check_raster_around(&raster(f32::NAN), tiles, square, |_| false).is_ok());
    // At the antimeridian the east neighbour of square 511 is square 0.
    let last = Square { x: 511, y: 20 };
    let first = Square { x: 0, y: 20 };
    assert!(check_raster_around(&raster(100.0), tiles, last, |other| other == first).is_ok());
}

/// Along the bank towards a void: one model's detail fades to nothing, and over another model
/// the ground goes over to that one's detail, never stepping by more than a sixth of the bank
/// between neighbours; a flat model has no detail.
#[test]
fn the_detail_fades_towards_a_void_and_hands_over_to_another_model_without_a_step() {
    let along = |models: &[Model]| -> Vec<f64> {
        (40..120)
            .map(|column| blended_detail(models, 1_000_000 - 60, 300_000 + column))
            .collect()
    };
    let alone = along(&[banked(7.0, 120)]);
    let over = along(&[banked(7.0, 120), banked(4.0, 160)]);
    for details in [&alone, &over] {
        assert!(details[0] > 3.0, "{}", details[0]);
        for pair in details.windows(2) {
            assert!((pair[1] - pair[0]).abs() <= 7.0 / f64::from(DETAIL_FADE_NODES) + 1e-9);
        }
    }
    assert_eq!(alone[79], 0.0);
    let under = blended_detail(&[banked(4.0, 160)], 1_000_000 - 60, 300_000 + 119);
    assert!((over[79] - under).abs() < 1e-9 && under > 3.0);
    assert!(blended_detail(&[banked(0.0, 160)], 1_000_000 - 60, 300_000 + 60).abs() < 1e-9);
}
