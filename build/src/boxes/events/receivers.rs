//! Receiver lattice, elevations and halo geometry for one z9 square's aircraft events.

use crate::dev4::Square;
use physics::doc29::atmosphere::receiver_impedance_db;
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::Path;
use tiles::aircraft_events::CELLS_PER_SIDE;
use tiles::geo::{LocalFrame, Mercator, TILES_PER_AXIS, TileId};
use tiles::square::read_held;
use tiles::terrain::Terrain;

/// Aircraft farther than this horizontally reach no cell's lowest band: the loudest row of any
/// class with the most Delta_I reaches 50 dB 18.4 km aside (a 747-400 departure at 5,250 m on the
/// production curves; evidence 2026-10-08, aircraft, review decision 3).
pub const EVENTS_REACH_M: f64 = 20_000.0;
/// The receiver above the ground (m), as the popup's.
pub(super) const RECEIVER_HEIGHT_M: f64 = 4.0;
/// The most the NPD curves gain at a receiver's elevation (Doc 29 4.2.1): +0.05 dB at the Dead
/// Sea's 430 m below sea level, less everywhere above it. The bounds carry it.
pub(super) const IMPEDANCE_MARGIN_DB: f64 = 0.1;
/// z16 cells per square side.
pub(super) const CELLS: usize = 8 * CELLS_PER_SIDE;
/// Cells per side of a block, the unit a flight's segment is first bounded on.
pub(super) const BLOCK: usize = 8;
pub(super) const BLOCKS: usize = CELLS / BLOCK;

/// The receivers of a square: each z16 cell's centre 4 m above the terrain, per row the local
/// frame's metres per Mercator unit, and the highest receiver.
pub(super) struct Receivers {
    pub(super) west: f64,
    pub(super) north: f64,
    pub(super) positions: Vec<Mercator>,
    pub(super) altitudes_m: Vec<f64>,
    /// What the NPD curves gain at each receiver's altitude ([`receiver_impedance_db`]).
    pub(super) impedances_db: Vec<f64>,
    pub(super) scales: Vec<[f64; 2]>,
    pub(super) highest_m: f64,
    /// Per block of [`BLOCK`] x [`BLOCK`] cells (row-major), its highest receiver.
    pub(super) block_tops_m: Vec<f64>,
}

impl Receivers {
    pub(super) fn new(square: Square, terrain_root: &Path) -> Result<Self, String> {
        let (west, north) = (f64::from(square.x * 8), f64::from(square.y * 8));
        let terrain_bytes = read_held(terrain_root, tiles::Kind::Terrain, square.tiles())?;
        let terrain: HashMap<TileId, Terrain> = terrain_bytes
            .par_iter()
            .map(|(tile, bytes)| Terrain::parse(bytes).map(|terrain| (*tile, terrain)))
            .collect::<Result<_, _>>()
            .map_err(|error| error.to_string())?;
        let cell = |index: usize| Mercator {
            x: west + ((index % CELLS) as f64 + 0.5) / CELLS_PER_SIDE as f64,
            y: north + ((index / CELLS) as f64 + 0.5) / CELLS_PER_SIDE as f64,
        };
        let positions: Vec<Mercator> = (0..CELLS * CELLS).map(cell).collect();
        let altitudes_m: Vec<f64> = positions
            .par_iter()
            .map(|&position| {
                let ground = terrain
                    .get(&TileId::containing(position))
                    .and_then(|terrain| terrain.sample(position))
                    .map_or(0.0, |sample| sample.height_m);
                ground + RECEIVER_HEIGHT_M
            })
            .collect();
        let scales = (0..CELLS)
            .map(|row| {
                let frame = LocalFrame::at(positions[row * CELLS + CELLS / 2]);
                [frame.east_m_per_unit, frame.north_m_per_unit]
            })
            .collect();
        let highest_m = altitudes_m
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let block_tops_m = (0..BLOCKS * BLOCKS)
            .map(|block| {
                let (row, column) = (block / BLOCKS * BLOCK, block % BLOCKS * BLOCK);
                (0..BLOCK * BLOCK)
                    .map(|cell| altitudes_m[(row + cell / BLOCK) * CELLS + column + cell % BLOCK])
                    .fold(f64::NEG_INFINITY, f64::max)
            })
            .collect();
        Ok(Receivers {
            west,
            north,
            positions,
            impedances_db: altitudes_m
                .iter()
                .map(|&altitude_m| receiver_impedance_db(altitude_m))
                .collect(),
            altitudes_m,
            scales,
            highest_m,
            block_tops_m,
        })
    }

    /// The fewest metres per Mercator unit east and north within the square (its poleward row).
    pub(super) fn least_scales(&self) -> [f64; 2] {
        self.scales.iter().fold([f64::INFINITY; 2], |least, scale| {
            [least[0].min(scale[0]), least[1].min(scale[1])]
        })
    }
}

/// The squares within [`EVENTS_REACH_M`] of `square` (more than its neighbours where squares are
/// narrower than the reach, near the poles), by the metres per Mercator unit at its poleward edge.
pub fn squares_within_reach(square: Square) -> Vec<Square> {
    let poleward = if square.y < 256 {
        square.y * 8
    } else {
        square.y * 8 + 8
    };
    let frame = LocalFrame::at(Mercator {
        x: f64::from(square.x * 8) + 4.0,
        y: f64::from(poleward).min(f64::from(TILES_PER_AXIS) - 1e-6),
    });
    let span = |metres_per_unit: f64| (EVENTS_REACH_M / (8.0 * metres_per_unit)).ceil() as i64;
    let (across, along) = (span(frame.east_m_per_unit), span(frame.north_m_per_unit));
    let mut squares = Vec::new();
    for dy in -along..=along {
        let y = i64::from(square.y) + dy;
        if !(0..512).contains(&y) {
            continue;
        }
        for dx in -across.min(255)..=across.min(255) {
            let x = (i64::from(square.x) + dx).rem_euclid(512);
            squares.push(Square {
                x: x as u32,
                y: y as u32,
            });
        }
    }
    squares
}

/// The squares a part's shuffle must hold for the events of `squares`: each with those within
/// reach (review decision 4: a halo by distance, the events written for the part's own squares).
pub fn halo(squares: &[Square]) -> Vec<Square> {
    let mut all: Vec<Square> = squares
        .iter()
        .flat_map(|&square| squares_within_reach(square))
        .collect();
    all.sort();
    all.dedup();
    all
}
