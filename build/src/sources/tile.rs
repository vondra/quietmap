//! One sources tile being assembled: its pieces in the order they come, the attributes they share
//! (equal ones stored once) and the decks under its lines. It starts empty, or from a tile's bytes
//! with everything they hold kept as it is.

use super::Converted;
use std::collections::HashMap;
use tiles::sources::{Attribute, Deck, Piece, Sources, attribute_key, encode};

#[derive(Default)]
pub struct TileSources {
    pieces: Vec<Piece>,
    attributes: Vec<Attribute>,
    decks: Vec<Deck>,
    attribute_at: HashMap<Vec<u8>, u32>,
}

impl TileSources {
    /// Everything `bytes` holds, in its order: encoded again it is the same bytes, or an error
    /// (the tile's writer stored it otherwise than this one does, and adding to it would change
    /// what it holds).
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let sources = Sources::parse(bytes).map_err(|error| error.to_string())?;
        let mut tile = TileSources::default();
        for index in 0..sources.attribute_count() as u32 {
            let mut attribute = (sources.attribute(index)).map_err(|error| error.to_string())?;
            attribute.display = (sources.display(index)).map_err(|error| error.to_string())?;
            (tile.attribute_at.entry(attribute_key(&attribute))).or_insert(index);
            tile.attributes.push(attribute);
        }
        // The lines come first, so a line's piece index is the one its deck names.
        for index in 0..sources.piece_count() {
            tile.pieces
                .push(sources.piece(index).map_err(|error| error.to_string())?);
            if let Some(altitude_m) = sources.deck(index) {
                tile.decks.push(Deck {
                    piece: index as u32,
                    altitude_m,
                });
            }
        }
        if tile.encode() != bytes {
            return Err("sources: the tile is not written back as it was read".into());
        }
        Ok(tile)
    }

    /// Whether a piece of the tile belongs to the contributor `group_key`.
    pub fn holds_group(&self, group_key: u64) -> bool {
        (self.attributes.iter()).any(|attribute| attribute.group_key == group_key)
    }

    pub fn push(&mut self, converted: Converted) {
        let Converted {
            ends,
            attribute,
            deck_m,
            ..
        } = converted;
        let attributes = &mut self.attributes;
        let attribute =
            *(self.attribute_at.entry(attribute_key(&attribute))).or_insert_with(|| {
                attributes.push(attribute);
                (attributes.len() - 1) as u32
            });
        if let Some(altitude_m) = deck_m {
            self.decks.push(Deck {
                piece: self.pieces.len() as u32,
                altitude_m,
            });
        }
        self.pieces.push(Piece { ends, attribute });
    }

    pub fn encode(&self) -> Vec<u8> {
        encode(&self.pieces, &self.attributes, &self.decks)
    }
}
