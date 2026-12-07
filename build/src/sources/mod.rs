//! Builds `sources` tiles: every ground source owned by a tile (the tile holding its midpoint, or
//! its point) with its emission per band and period, from one converter per layer, and one display
//! table per tile with identical records stored once.

pub mod airport;
pub mod bells;
pub mod building;
pub mod building_plant;
pub mod building_rows;
pub mod bus;
mod bus_gtfs;
mod bus_model_fit;
mod bus_model_rows;
pub mod bus_model_table;
mod bus_shape_match;
mod bus_timetables;
pub mod calls;
pub mod cells;
pub mod decks;
pub mod events;
pub mod facilities;
pub mod industry;
pub mod leisure;
pub mod motorcycles;
mod national_train_km;
pub mod opening_hours;
pub mod outside;
pub mod people;
pub mod period_shares;
pub mod prayer_times;
pub mod rail;
mod rail_traffic;
pub mod ranges;
pub mod road;
pub mod road_copies;
pub mod road_counts;
pub mod road_junctions;
pub mod road_model_fit;
mod road_model_regression;
mod road_model_rows;
pub mod road_reference_fit;
mod road_reference_screen;
pub mod road_slope;
pub mod road_traffic;
pub mod runs;
pub mod ship;
pub mod tagged_speeds;
pub mod tent;
pub mod train_scale_fit;
pub mod turbines;
pub mod venue_seating_fit;
pub mod venues;
pub mod water;
pub mod worship;

use crate::climate::Climate;
use crate::dev4::{Dev4, Square};
use crate::source_tables::SourceTables;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use tent::FreightNetwork;
use tiles::geo::{GlobalSteps, TileId};
use tiles::sources::{Attribute, Deck, Piece, attribute_key, encode};
use tiles::square::SquareWriter;
use tiles::{COMPLETION_MARKER, Kind};

/// int16 steps per tile and the world's width in steps.
const TILE_STEPS: i64 = 32_768;
const WORLD_STEPS: i64 = TILE_STEPS << tiles::geo::ZOOM;

/// The global steps of a z9 square (inclusive): a neighbour's rows matter to the square being
/// built only where they reach into it, and a converter may skip the others before converting
/// them (a road row is some metres long, a square tens of kilometres).
#[derive(Debug, Clone, Copy)]
pub struct Reach {
    min: GlobalSteps,
    max: GlobalSteps,
}

impl Reach {
    pub fn of_square(square: Square) -> Self {
        let side = TILE_STEPS * 8;
        let (x, y) = (i64::from(square.x) * side, i64::from(square.y) * side);
        Reach {
            min: GlobalSteps { x, y },
            max: GlobalSteps {
                x: x + side - 1,
                y: y + side - 1,
            },
        }
    }

    /// Whether the box of a piece from `a` to `b` meets the square (a piece across the
    /// antimeridian spans the world here, so it is always kept).
    pub fn touches(&self, a: GlobalSteps, b: GlobalSteps) -> bool {
        a.x.min(b.x) <= self.max.x
            && a.x.max(b.x) >= self.min.x
            && a.y.min(b.y) <= self.max.y
            && a.y.max(b.y) >= self.min.y
    }
}

/// One converted piece with its owner tile and attribute, and on a bridge the deck's altitude (m)
/// at its two ends.
pub struct Converted {
    pub tile: TileId,
    pub ends: [[i16; 2]; 2],
    pub attribute: Attribute,
    pub deck_m: Option<[f64; 2]>,
}

/// A part of a straight piece inside one tile: its tile, its ends (tile steps) and where they lie
/// along the piece (0 at its start, 1 at its end).
pub struct Part {
    pub tile: TileId,
    pub ends: [[i16; 2]; 2],
    pub along: [f64; 2],
}

impl Part {
    /// A deck's altitude at the part's ends, from the piece's deck at its start and end.
    pub fn deck(&self, piece_deck_m: Option<[f64; 2]>) -> Option<[f64; 2]> {
        piece_deck_m.map(|[start, end]| self.along.map(|t| start + t * (end - start)))
    }
}

/// A straight piece split at tile edges into parts that each lie inside one tile, so a ring's
/// sources never reach into a ring not yet read. Each part's ends are clamped inside its tile
/// (local -16,384..=16,383; the far edge belongs to the neighbour), losing under one step.
pub fn split_at_tile_edges(start: GlobalSteps, end: GlobalSteps) -> Vec<Part> {
    let dx = (end.x - start.x + WORLD_STEPS / 2).rem_euclid(WORLD_STEPS) - WORLD_STEPS / 2;
    let dy = end.y - start.y;
    let mut cuts = vec![0.0, 1.0];
    for (from, delta) in [(start.x, dx), (start.y, dy)] {
        if delta != 0 {
            let (lo, hi) = (from.min(from + delta), from.max(from + delta));
            let mut edge = (lo.div_euclid(TILE_STEPS) + 1) * TILE_STEPS;
            while edge < hi {
                cuts.push((edge - from) as f64 / delta as f64);
                edge += TILE_STEPS;
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    let at = |t: f64| {
        [
            start.x as f64 + t * dx as f64,
            start.y as f64 + t * dy as f64,
        ]
    };
    let mut parts = Vec::new();
    for pair in cuts.windows(2) {
        let (a, b, middle) = (at(pair[0]), at(pair[1]), at(0.5 * (pair[0] + pair[1])));
        let tile = TileId::containing(
            GlobalSteps {
                x: middle[0].floor() as i64,
                y: middle[1].floor() as i64,
            }
            .to_mercator(),
        );
        let centre = tile.centre_steps();
        let local = |p: [f64; 2]| {
            let x = (p[0].round() as i64 - centre.x + WORLD_STEPS / 2).rem_euclid(WORLD_STEPS)
                - WORLD_STEPS / 2;
            [
                x.clamp(-16_384, 16_383) as i16,
                (p[1].round() as i64 - centre.y).clamp(-16_384, 16_383) as i16,
            ]
        };
        let ends = [local(a), local(b)];
        if ends[0] != ends[1] {
            parts.push(Part {
                tile,
                ends,
                along: [pair[0], pair[1]],
            });
        }
    }
    parts
}

/// Metres between two places (latitude, longitude) a few kilometres apart, on the local sphere.
pub fn metres(a: (f64, f64), b: (f64, f64)) -> f64 {
    const METRES_PER_DEGREE: f64 = 111_195.0;
    let north = (b.0 - a.0) * METRES_PER_DEGREE;
    let east = (b.1 - a.1) * METRES_PER_DEGREE * (0.5 * (a.0 + b.0)).to_radians().cos();
    north.hypot(east)
}

/// A display group's key, stable across tiles and builds: FNV-1a over the parts.
pub fn group_key(parts: &[&str]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes().chain(std::iter::once(0)) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// A display's positional fields, as a converter writes them: one JSON array of its layer's fields
/// (`tiles::sources::display_fields`).
pub fn fields(display: serde_json::Value) -> Vec<serde_json::Value> {
    let serde_json::Value::Array(fields) = display else {
        panic!("a display is a JSON array: {display}")
    };
    fields
}

/// A source heard in use: its share of each period sounding as its display writes it, rounded up to
/// the display's five decimals so a period with energy never falls silent.
pub fn displayed_duty(shares: [f64; 3]) -> [f64; 3] {
    shares.map(|share| (share.min(1.0) * 1e5).ceil() / 1e5)
}

/// A source's object as its display writes it: the group key of the source it is a part of, as
/// the popup writes a group's id.
pub fn object_key(group_key: u64) -> String {
    format!("{group_key:016x}")
}

/// The mapped places whose sound the buildings carry: places of worship (bells, calls to prayer)
/// and bars, restaurants and cafés (the people outside them).
#[derive(Clone, Copy)]
pub struct Places<'a> {
    pub facilities: &'a crate::facilities::Dataset,
    pub worship: Option<&'a worship::WorshipSites>,
    pub venues: Option<&'a venues::Venues>,
}

/// Writes the sources tiles of `squares`, with the airport ground operations of the complete
/// traffic pass under `airport_traffic`, and logs their bridge decks. A dev4 row is owned by the dev4 square of its midpoint,
/// which may round into a neighbour's tile here, and an area source spreads over its site, so each
/// square also converts its neighbours and keeps the sources its own tiles own (industry reads the
/// neighbours itself, for its facility joins). Returns the number of tiles written.
pub fn build(
    (dev4, climate, network, turbines, water, ships, tables): (
        &Dev4,
        &Climate,
        &FreightNetwork,
        &turbines::Turbines,
        &water::Water,
        &Path,
        &SourceTables,
    ),
    (airport_traffic, road_traffic, bus, places): (
        &Path,
        Option<&Path>,
        Option<&bus::BusRoutes>,
        Places,
    ),
    squares: &[Square],
    (terrain, out): (&Path, &Path),
) -> Result<usize, String> {
    crate::ships::check_squares(ships, squares)?;
    places.facilities.require_source_context(squares)?;
    if !airport_traffic.join(COMPLETION_MARKER).exists() {
        return Err(format!(
            "{}: no complete airport traffic",
            airport_traffic.display()
        ));
    }
    // The military fields are decided once for the world: a field's parts lie in any square.
    let military_rows = (places.facilities)
        .industrial_rows_of_type(physics::emission::industrial::SOURCE_MILITARY_RANGE)?;
    let military_rows =
        (military_rows.into_iter().map(industry::row_of)).collect::<Result<Vec<_>, String>>()?;
    let military = ranges::Fields::resolve(military_rows, &tables.ranges)?;
    let built = squares
        .par_iter()
        .map(|&square| {
            build_square(
                (dev4, climate, network, turbines, water, ships, tables),
                (airport_traffic, road_traffic, bus, places, &military),
                square,
                (terrain, out),
            )
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut decks = decks::DeckCounts::default();
    for &(_, counts) in &built {
        decks += counts;
    }
    eprintln!(
        "decks: {} with {} bridge rows; on the ground {} branched or closed, {} with an end \
         meeting no approach, {} without terrain",
        decks.decks,
        decks.rows,
        decks.branched_or_closed,
        decks.without_approach,
        decks.without_terrain
    );
    Ok(built.iter().map(|&(tiles, _)| tiles).sum())
}

/// The sources of one square as its file (the squares build in parallel, each within its own
/// memory): the tiles written and the count of its decks.
fn build_square(
    (dev4, climate, network, turbines, water, ships, tables): (
        &Dev4,
        &Climate,
        &FreightNetwork,
        &turbines::Turbines,
        &water::Water,
        &Path,
        &SourceTables,
    ),
    (airport_traffic, road_traffic, bus, places, military): (
        &Path,
        Option<&Path>,
        Option<&bus::BusRoutes>,
        Places,
        &ranges::Fields,
    ),
    square: Square,
    (terrain, out): (&Path, &Path),
) -> Result<(usize, decks::DeckCounts), String> {
    let owned = |item: &Converted| Square::of(item.tile) == square;
    let mut converted = Vec::new();
    // The industrial sites the buildings of the square and its neighbours may stand in.
    let mut around: Vec<Square> = (square.with_neighbours().into_iter())
        .flat_map(Square::with_neighbours)
        .collect();
    around.sort_unstable_by_key(|square| (square.x, square.y));
    around.dedup();
    let industrial_sites = industry::site_outlines(places.facilities, &around)?;
    let reach = Reach::of_square(square);
    let decks = decks::Decks::of_square(dev4, square, terrain)?;
    let mut water_tiles = water.tiles();
    for neighbour in square.with_neighbours() {
        let road_reach = (neighbour != square).then_some(reach);
        let buildings_mapped = road::convert(
            (dev4, &climate.mean, road_traffic, bus, tables),
            neighbour,
            road_reach,
            &decks,
            &mut converted,
        )?;
        rail::convert((dev4, network, tables), neighbour, &decks, &mut converted)?;
        leisure::convert(
            dev4,
            places.facilities,
            neighbour,
            (
                road_traffic.filter(|_| buildings_mapped),
                places.venues,
                tables,
            ),
            &mut converted,
        )?;
        building::convert(
            dev4,
            (climate, places, tables),
            (neighbour, &industrial_sites),
            &mut converted,
        )?;
        ship::convert(ships, neighbour, &mut water_tiles, &mut converted)?;
        airport::convert(airport_traffic, neighbour, &mut converted)?;
        converted.retain(owned);
    }
    industry::convert(dev4, places.facilities, square, &mut converted)?;
    military.convert(square, &mut converted);
    turbines::convert(turbines, square, &mut converted);
    converted.retain(owned);
    let mut by_tile: BTreeMap<TileId, Vec<Converted>> = BTreeMap::new();
    for item in converted {
        by_tile.entry(item.tile).or_default().push(item);
    }
    let mut writer = SquareWriter::create(out, Kind::Sources, square)?;
    for tile in square.tiles() {
        let Some(items) = by_tile.remove(&tile) else {
            continue;
        };
        let mut attributes: Vec<Attribute> = Vec::new();
        let mut index: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut pieces = Vec::with_capacity(items.len());
        let mut decks = Vec::new();
        for Converted {
            ends,
            attribute,
            deck_m,
            ..
        } in items
        {
            let attribute = *index.entry(attribute_key(&attribute)).or_insert_with(|| {
                attributes.push(attribute);
                (attributes.len() - 1) as u32
            });
            if let Some(altitude_m) = deck_m {
                decks.push(Deck {
                    piece: pieces.len() as u32,
                    altitude_m,
                });
            }
            pieces.push(Piece { ends, attribute });
        }
        writer.add(tile, &encode(&pieces, &attributes, &decks))?;
    }
    Ok((writer.finish()?, decks.counts))
}

#[cfg(test)]
mod tests {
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
}
