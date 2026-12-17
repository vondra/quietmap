//! Tests for `roll_tiles`.

use super::*;

#[test]
fn missing_land_outside_partial_terrain_is_not_verified_ocean() {
    let root = tempfile::tempdir().unwrap();
    let ocean = Mercator::from_degrees(0.0, 0.0);
    let mut ground = Ground {
        root: root.path(),
        tiles: HashMap::new(),
        coverage: Some([crate::dev4::Square::of(TileId::containing(ocean))].into()),
    };
    assert_eq!(ground.height_m(ocean).unwrap(), 0.0);
    assert!(ground.height_m(Mercator::from_degrees(51.5, -0.2)).is_err());
}
