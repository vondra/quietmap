//! Tests for `dev4`.

use super::*;
use tiles::geo::{GlobalSteps, Mercator, TileId, WGS84_A_M};

#[test]
fn z30_cells_land_on_their_tile() {
    // Vinohrady in dev4's grid (z30, y north) against its z12 tile 2212/1387.
    let global = z30_to_global(579_939_889, 709_936_176);
    let tile = TileId::containing(global.to_mercator());
    assert_eq!(tile, TileId { x: 2212, y: 1387 });
    let (lat, lon) = global.to_mercator().to_degrees();
    assert!((lat - 50.075).abs() < 0.001 && (lon - 14.44).abs() < 0.001);
    assert_eq!(z30_to_global(0, (1 << 30) - 1), GlobalSteps { x: 0, y: 0 });
    assert_eq!(z30_to_global(7, (1 << 30) - 8), GlobalSteps { x: 1, y: 1 });
    let _ = Mercator::from_degrees(0.0, 0.0);
}

#[test]
fn degrees_snap_to_the_z30_cell_whose_corner_they_decode_to() {
    for cell in [
        (579_939_889, 709_936_176),
        (1 << 29, 1 << 29),
        (12, 1_000_000_000),
    ] {
        let (lat, lon) = z30_corner_degrees(cell.0, cell.1);
        let [x, y] = z30_corner_mercator_m(cell.0, cell.1);
        let inside = |m: f64| m + 0.5 * Z30_QUANTUM_M;
        let (lat_inside, lon_inside) = (
            (2.0 * (inside(y) / WGS84_A_M).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees(),
            (inside(x) / WGS84_A_M).to_degrees(),
        );
        assert_eq!(degrees_to_z30(lat_inside, lon_inside), cell, "{lat} {lon}");
    }
}

#[test]
fn prague_square_window_matches_the_file_sizes() {
    // dem.u16le of z9/276/173 holds 1,627 x 2,533 nodes (8,242,382 bytes).
    let window = z9_raster_window(Square { x: 276, y: 173 });
    assert_eq!((window.rows, window.columns), (1_627, 2_533));
    assert_eq!((window.north_node, window.west_node), (181_042, 50_625));
}
