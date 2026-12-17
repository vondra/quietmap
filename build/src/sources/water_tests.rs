//! Tests for `water`.

use super::*;

#[test]
fn tiles_are_named_by_their_south_west_corner_as_worldcover_names_them() {
    assert_eq!(tile_name(corner_of(39.5, -0.5)), "N39W003");
    assert_eq!(tile_name(corner_of(-53.2, 169.5)), "S54E168");
    assert_eq!(tile_name(corner_of(0.5, -180.0)), "N00W180");
}

/// A tile of the grid reads its cells, row 0 at its north edge; one the grid lacks is sea.
#[test]
fn a_point_reads_its_cell_and_the_open_sea_is_water() {
    let directory = std::env::temp_dir().join(format!("water-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("esa_worldcover_grid.geojson"),
        r#"{"features": [{"properties": {"ll_tile": "N39W003"}}]}"#,
    )
    .unwrap();
    let mut cells = vec![0u8; CELLS * CELLS];
    // The cell of 41.9996 N 2.9996 W (the tile's north-west corner) and of 39.0004 N 0.0004 W.
    cells[0] = 100;
    cells[CELLS * CELLS - 1] = 40;
    let file = std::fs::File::create(directory.join("N39W003.water")).unwrap();
    zstd::stream::copy_encode(&cells[..], file, 3).unwrap();
    let water = Water::open(&directory).unwrap();
    let mut tiles = water.tiles();
    assert_eq!(tiles.share(41.9996, -2.9996).unwrap(), 1.0);
    assert_eq!(tiles.share(39.0004, -0.0004).unwrap(), 0.4);
    assert_eq!(tiles.share(40.5, -1.5).unwrap(), 0.0);
    assert_eq!(tiles.share(10.0, -30.0).unwrap(), 1.0);
    // Across the antimeridian a longitude a world away reads the same cell.
    assert_eq!(tiles.share(39.0004, 359.9996).unwrap(), 0.4);
    std::fs::remove_dir_all(&directory).unwrap();
}
