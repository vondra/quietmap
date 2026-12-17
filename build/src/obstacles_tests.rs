//! Tests for `obstacles`.

use super::*;

#[test]
fn a_wall_longer_than_the_frame_keeps_its_parts_inside() {
    let tile = TileId { x: 2426, y: 1619 };
    let centre = tile.centre_steps();
    let at = |dx: i64, dy: i64| GlobalSteps {
        x: centre.x + dx,
        y: centre.y + dy,
    };
    // A straight wall from 3 tiles west to 3 tiles east through the tile's centre.
    let wall = [at(-98_304, 0), at(0, 0), at(98_304, 0)];
    let parts = wall_parts(tile, &wall);
    assert_eq!(parts, vec![vec![[-32_767, 0], [0, 0], [32_767, 0]]]);
    // Leaving the frame and coming back: two parts.
    let detour = [at(-100, 0), at(-100, 50_000), at(100, 50_000), at(100, 0)];
    let parts = wall_parts(tile, &detour);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], vec![[-100, 0], [-100, 32_767]]);
    assert_eq!(parts[1], vec![[100, 32_767], [100, 0]]);
    // Wholly outside: nothing.
    assert!(wall_parts(tile, &[at(40_000, 0), at(50_000, 0)]).is_empty());
}
