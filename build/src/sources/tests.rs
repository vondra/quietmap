//! Tests for `sources`.

use super::*;

/// A neighbour's row counts when its box meets the square: inside, across the edge, or
/// touching it; a row one step outside does not.
#[test]
fn a_reach_keeps_the_rows_that_meet_its_square() {
    let reach = Reach::of_square(Square { x: 276, y: 173 });
    let west = 276 * 8 * TILE_STEPS;
    let north = 173 * 8 * TILE_STEPS;
    let at = |x: i64, y: i64| GlobalSteps { x, y };
    assert!(reach.touches(at(west + 5, north + 5), at(west + 50, north + 9)));
    assert!(reach.touches(at(west - 40, north + 5), at(west + 10, north + 5)));
    assert!(reach.touches(at(west - 40, north + 5), at(west, north + 5)));
    assert!(!reach.touches(at(west - 40, north + 5), at(west - 1, north + 5)));
    let south = north + 8 * TILE_STEPS;
    assert!(!reach.touches(at(west + 5, south), at(west + 9, south + 30)));
    assert!(reach.touches(at(west + 5, south - 1), at(west + 9, south + 30)));
}

#[test]
fn pieces_split_at_tile_edges_stay_inside_their_tiles() {
    let tile = TileId { x: 2212, y: 1387 };
    let (start, end) = (tile.global([16_000, 0]), tile.global([17_000, 100]));
    let parts = split_at_tile_edges(start, end);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].tile, tile);
    assert_eq!(parts[0].ends[0], [16_000, 0]);
    assert_eq!(parts[0].ends[1][0], 16_383, "clamped inside the owner tile");
    assert_eq!(parts[1].tile, TileId { x: 2213, y: 1387 });
    assert_eq!(parts[1].ends[0][0], -16_384);
    assert_eq!((parts[0].along[0], parts[1].along[1]), (0.0, 1.0));
    assert_eq!(parts[0].along[1], parts[1].along[0]);
    // A deck from 10 m to 20 m along the piece: each part carries it at its own ends.
    let decks = parts
        .iter()
        .map(|part| part.deck(Some([10.0, 20.0])).unwrap());
    let decks: Vec<[f64; 2]> = decks.collect();
    assert_eq!((decks[0][0], decks[1][1]), (10.0, 20.0));
    assert_eq!(decks[0][1], decks[1][0]);
    assert_eq!(parts[0].deck(None), None);
    assert_eq!(
        split_at_tile_edges(start, tile.global([16_100, 50])).len(),
        1
    );
    // Across the antimeridian: two parts, one on each side.
    let (west_end, east_start) = (TileId { x: 4095, y: 5 }, TileId { x: 0, y: 5 });
    let parts = split_at_tile_edges(
        west_end.global([16_000, 0]),
        east_start.global([-16_000, 0]),
    );
    assert_eq!(
        parts.iter().map(|p| p.tile).collect::<Vec<_>>(),
        vec![west_end, east_start]
    );
}
