//! The fields added to a tree written without them: what a tile held stays, a field is added once.

use super::*;
use crate::sources::cells::point_piece;
use crate::sources::fields;
use crate::sources::ranges::tests::{mapped, ranges, square};
use serde_json::json;
use tiles::sources::{Attribute, Deck, GROUND_FROM_TERRAIN, Layer, Piece, Sources, encode};
use tiles::square::{read_tile, square_path};

/// A tile as a builder from before the fields wrote it: a street's line on a bridge and a works'
/// point, its display the nine fields the industrial layer had then.
fn tile_of_an_earlier_builder() -> Vec<u8> {
    let attribute = |layer, group_key, display| Attribute {
        layer,
        height_m: 0.05,
        ground_percent: GROUND_FROM_TERRAIN,
        platform_half_width_m: 3.5,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key,
        emission: [[61.25; 8], [58.0; 8], [f64::NEG_INFINITY; 8]],
        display,
    };
    let street = fields(json!(["Bridge Street", null, "residential"]));
    let works = fields(json!([
        "Works",
        "industrial",
        1000,
        null,
        4,
        null,
        null,
        95.5,
        7
    ]));
    let pieces = [
        Piece {
            ends: [[5, 5], [5, 5]],
            attribute: 1,
        },
        Piece {
            ends: [[-100, 20], [300, 40]],
            attribute: 0,
        },
    ];
    let decks = [Deck {
        piece: 1,
        altitude_m: [12.2, 12.4],
    }];
    let attributes = [
        attribute(Layer::Road, 11, street),
        attribute(Layer::Industry, 12, works),
    ];
    encode(&pieces, &attributes, &decks)
}

/// A field's points come after everything its tile held, which reads as before: pieces, their
/// attributes and displays, the deck. The square's other tiles are copied; a square without a file
/// gets one for its field; a square without a field gets none. The tree read is a complete one
/// and never the one written, and a tree that already holds the field is refused, or the field
/// would sound twice.
#[test]
fn a_fields_points_follow_what_its_tile_held_and_are_added_once() {
    let typical = ranges(json!([]));
    let rows = vec![
        mapped(1, "range", &square(14.0, 0.001, 0.01)),
        mapped(2, "range", &square(40.0, 0.001, 0.01)),
    ];
    let fields = Fields::resolve(rows, &typical).unwrap();
    let (field_tile, _) = point_piece(0.006, 14.005);
    let (bare_tile, _) = point_piece(0.006, 40.005);
    let (with_base, without_base) = (Square::of(field_tile), Square::of(bare_tile));
    let other_tile = (with_base.tiles().find(|&tile| tile != field_tile)).unwrap();
    let silent = Square { x: 3, y: 3 };
    let directory = tempfile::tempdir().unwrap();
    let (base, out) = (directory.path().join("base"), directory.path().join("out"));
    let held = tile_of_an_earlier_builder();
    for square in [with_base, silent] {
        let mut writer = SquareWriter::create(&base, Kind::Sources, square).unwrap();
        for tile in square.tiles() {
            if tile == field_tile || tile == other_tile || square == silent {
                writer.add(tile, &held).unwrap();
            }
        }
        writer.finish().unwrap();
    }

    let squares = [with_base, without_base, silent];
    let refused = build(&fields, &squares, (&base, &out)).unwrap_err();
    assert!(refused.contains("not a complete release"), "{refused}");
    assert!(!out.exists());
    let manifest = br#"{"year":"2000","as_of":"2001-01-01"}"#;
    tiles::mark_year_complete(&base, manifest, "a tree from before the fields").unwrap();
    for inside in ["../base", "stage/2000"] {
        let refused = build(&fields, &squares, (&base, &base.join(inside))).unwrap_err();
        assert!(refused.contains("--out lies in --base"), "{refused}");
    }
    assert!(!base.join("stage").exists());
    assert_eq!(
        read_tile(&base, field_tile, Kind::Sources),
        Ok(Some(held.clone()))
    );
    assert_eq!(build(&fields, &squares, (&base, &out)), Ok((2, 2)));
    assert!(!square_path(&out, Kind::Sources, silent).exists());
    let read = |tile| read_tile(&out, tile, Kind::Sources).unwrap().unwrap();
    assert_eq!(read(other_tile), held);

    let (bytes, bare) = (read(field_tile), read(bare_tile));
    let (before, after) = (
        Sources::parse(&held).unwrap(),
        Sources::parse(&bytes).unwrap(),
    );
    let whole = |sources: &Sources, index: usize| {
        let piece = sources.piece(index).unwrap();
        let attribute = sources.attribute(piece.attribute).unwrap();
        let display = sources.display(piece.attribute).unwrap();
        (piece.ends, attribute, display, sources.deck(index))
    };
    for index in 0..before.piece_count() {
        assert_eq!(whole(&after, index), whole(&before, index));
    }
    let added = Sources::parse(&bare).unwrap();
    assert!(added.piece_count() > 100, "a lattice of 75 m cells");
    assert_eq!(
        after.piece_count(),
        before.piece_count() + added.piece_count()
    );
    for index in 0..added.piece_count() {
        let (ends, attribute, display, deck) = whole(&after, before.piece_count() + index);
        assert_eq!(ends[0], ends[1]);
        assert_eq!((attribute.layer, deck), (Layer::Industry, None));
        assert_eq!(display[1], json!("military_range"));
    }

    let again = directory.path().join("again");
    tiles::mark_year_complete(&out, manifest, "the tree with the fields").unwrap();
    let refused = build(&fields, &squares, (&out, &again)).unwrap_err();
    assert!(
        refused.contains("already holds pieces of the field"),
        "{refused}"
    );
}

/// A tile this writer would store otherwise than its bytes (here a text no display names) is
/// refused, not rewritten: adding to it would change what the tile held.
#[test]
fn a_tile_that_would_not_be_written_back_to_the_byte_is_refused() {
    let held = tile_of_an_earlier_builder();
    assert!(TileSources::read(&held).is_ok());
    let mut padded = held.clone();
    padded.extend_from_slice(&[1, 0, b'x']);
    let strings = u32::from_le_bytes(padded[32..36].try_into().unwrap()) + 3;
    padded[32..36].copy_from_slice(&strings.to_le_bytes());
    assert!(Sources::parse(&padded).is_ok());
    assert!(TileSources::read(&padded).is_err());
}
