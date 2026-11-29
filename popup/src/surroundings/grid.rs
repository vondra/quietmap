//! The pixels a tile of the surroundings is drawn from: rectangles of a zoom's pixels, their
//! places in a frame's metres, and the total's cells of an archive.

use super::decode_tiles;
use std::collections::HashMap;
use tiles::geo::{LocalFrame, Mercator};
use tiles::hm3::{Metric, NO_LEVEL, TILE_PX};
use tiles::pmtiles::PmTilesArchive;

pub(super) const SIDE: i64 = TILE_PX as i64;

/// A rectangle of the zoom's pixels, from its north-west one (x not wrapped), east and south.
#[derive(Clone, Copy)]
pub(super) struct Rectangle {
    pub(super) west: i64,
    pub(super) north: i64,
    pub(super) width: usize,
    pub(super) height: usize,
}

impl Rectangle {
    pub(super) fn between(low: [i64; 2], high: [i64; 2]) -> Self {
        Rectangle {
            west: low[0],
            north: low[1],
            width: (high[0] - low[0]).max(0) as usize,
            height: (high[1] - low[1]).max(0) as usize,
        }
    }

    pub(super) fn high(&self) -> [i64; 2] {
        [
            self.west + self.width as i64,
            self.north + self.height as i64,
        ]
    }

    /// The smallest rectangle holding this one and `other`.
    pub(super) fn with(&self, other: &Rectangle) -> Self {
        let (high, other_high) = (self.high(), other.high());
        Rectangle::between(
            [self.west.min(other.west), self.north.min(other.north)],
            [high[0].max(other_high[0]), high[1].max(other_high[1])],
        )
    }

    /// The rectangle in the copy of the world, which repeats every `per_axis` pixels eastward,
    /// nearest the column `west`: a building's anchor may lie across the date line from a tile.
    pub(super) fn in_the_world_copy_nearest(mut self, west: i64, per_axis: i64) -> Self {
        self.west += ((west - self.west) as f64 / per_axis as f64).round() as i64 * per_axis;
        self
    }

    pub(super) fn holds_pixel(&self, px: i64, py: i64) -> bool {
        let high = self.high();
        (self.west..high[0]).contains(&px) && (self.north..high[1]).contains(&py)
    }

    /// The index of a pixel the rectangle holds.
    pub(super) fn at(&self, px: i64, py: i64) -> usize {
        (py - self.north) as usize * self.width + (px - self.west) as usize
    }

    /// The pixel at an index of the rectangle.
    pub(super) fn pixel(&self, at: usize) -> (i64, i64) {
        (
            self.west + (at % self.width) as i64,
            self.north + (at / self.width) as i64,
        )
    }

    pub(super) fn pixels(&self) -> impl Iterator<Item = (i64, i64)> + use<> {
        let rectangle = *self;
        (0..self.width * self.height).map(move |at| rectangle.pixel(at))
    }
}

/// The zoom's pixels in a frame's metres.
#[derive(Clone, Copy)]
pub(super) struct Pixels {
    pub(super) frame: LocalFrame,
    pub(super) per_z12_tile: f64,
}

impl Pixels {
    pub(super) fn centre(&self, px: i64, py: i64) -> [f64; 2] {
        self.frame.to_metres(Mercator {
            x: (px as f64 + 0.5) / self.per_z12_tile,
            y: (py as f64 + 0.5) / self.per_z12_tile,
        })
    }

    /// A pixel's width and height (m).
    pub(super) fn metres(&self) -> [f64; 2] {
        [self.frame.east_m_per_unit, self.frame.north_m_per_unit]
            .map(|metres| metres / self.per_z12_tile)
    }

    /// The pixels (x not wrapped) holding the box `low` to `high` of the frame's metres.
    pub(super) fn holding(&self, low: [f64; 2], high: [f64; 2]) -> Rectangle {
        let pixel = |metres: [f64; 2]| {
            let place = self.frame.to_mercator(metres);
            [place.x, place.y].map(|unit| (unit * self.per_z12_tile).floor() as i64)
        };
        let (north_west, south_east) = (pixel([low[0], high[1]]), pixel([high[0], low[1]]));
        Rectangle::between(north_west, south_east.map(|last| last + 1))
    }
}

/// The archive's tiles decoded so far, `None` one it lacks.
pub(super) struct Archive {
    pub(super) archive: PmTilesArchive,
    pub(super) zoom: u8,
    pub(super) metric: Metric,
    pub(super) tiles: HashMap<(u32, u32), Option<Vec<u8>>>,
}

impl Archive {
    /// The total's cell at each pixel of the rectangle, [`NO_LEVEL`] beyond the map or the
    /// archive's tiles.
    pub(super) fn cells(&mut self, rectangle: &Rectangle) -> Result<Vec<u8>, String> {
        let per_axis = SIDE << self.zoom;
        let in_map = |py: i64| (0..per_axis).contains(&py);
        let tile_of = |px: i64, py: i64| {
            (
                px.div_euclid(SIDE).rem_euclid(per_axis / SIDE) as u32,
                (py / SIDE) as u32,
            )
        };
        let mut wanted = Vec::new();
        for (px, py) in rectangle.pixels().filter(|&(_, py)| in_map(py)) {
            let tile = tile_of(px, py);
            if !self.tiles.contains_key(&tile) && !wanted.contains(&tile) {
                wanted.push(tile);
            }
        }
        let mut read = decode_tiles(&self.archive, self.zoom, self.metric, &wanted)?;
        for tile in wanted {
            self.tiles.insert(tile, read.remove(&tile));
        }
        Ok((rectangle.pixels())
            .map(
                |(px, py)| match in_map(py).then(|| &self.tiles[&tile_of(px, py)]) {
                    Some(Some(tile)) => {
                        tile[py.rem_euclid(SIDE) as usize * TILE_PX + px.rem_euclid(SIDE) as usize]
                    }
                    _ => NO_LEVEL,
                },
            )
            .collect())
    }
}
