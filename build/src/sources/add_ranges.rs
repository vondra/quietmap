//! The military fields' points added to the sources of a tree written without them: a year whose
//! sources a builder from before the fields wrote, and whose other layers are not built again for
//! them. A square a field emits in is written anew: each tile its points fall in keeps every
//! piece, attribute and deck it holds, to the byte, and the points follow them; its other tiles
//! are copied. A square no field emits in gets no file, so the files written are the ones to take.

use super::Converted;
use super::ranges::Fields;
use super::tile::TileSources;
use crate::dev4::Square;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use tiles::Kind;
use tiles::geo::TileId;
use tiles::square::{SquareWriter, read_held};

/// Writes under `out` the sources of every square of `squares` a field emits in, from those of
/// the complete year tree `base`, which stays as it is. Returns the tiles that took a field's
/// points and the squares written.
pub fn build(
    fields: &Fields,
    squares: &[Square],
    (base, out): (&Path, &Path),
) -> Result<(usize, usize), String> {
    // A base that is no tree would be read as one without sources: the fields' points alone.
    tiles::check_year_complete(base)?;
    // The tree read is never written: neither over its files nor into a directory of its own.
    let read = base.canonicalize().map_err(|error| error.to_string())?;
    let written = std::path::absolute(out).map_err(|error| error.to_string())?;
    let nearest = (written.ancestors()).find_map(|known| known.canonicalize().ok());
    if nearest.is_none_or(|nearest| nearest.starts_with(&read)) {
        return Err("add-ranges: --out lies in --base, which is only read".into());
    }
    let added = squares
        .par_iter()
        .map(|&square| add_to_square(fields, square, (base, out)))
        .collect::<Result<Vec<usize>, String>>()?;
    Ok((
        added.iter().sum(),
        added.iter().filter(|&&tiles| tiles > 0).count(),
    ))
}

/// The tiles of `square` that took a field's points; none, and no file, where no field emits.
fn add_to_square(
    fields: &Fields,
    square: Square,
    (base, out): (&Path, &Path),
) -> Result<usize, String> {
    let mut points = Vec::new();
    fields.convert(square, &mut points);
    let mut by_tile: BTreeMap<TileId, Vec<Converted>> = BTreeMap::new();
    for point in points {
        by_tile.entry(point.tile).or_default().push(point);
    }
    if by_tile.is_empty() {
        return Ok(0);
    }
    let added = by_tile.len();
    let mut held: HashMap<TileId, Vec<u8>> = read_held(base, Kind::Sources, square.tiles())?
        .into_iter()
        .collect();
    let mut writer = SquareWriter::create(out, Kind::Sources, square)?;
    for tile in square.tiles() {
        let bytes = held.remove(&tile);
        let Some(points) = by_tile.remove(&tile) else {
            if let Some(bytes) = bytes {
                writer.add(tile, &bytes)?;
            }
            continue;
        };
        let mut sources = match bytes {
            Some(bytes) => {
                TileSources::read(&bytes).map_err(|error| format!("{tile:?}: {error}"))?
            }
            None => TileSources::default(),
        };
        // Added twice, a field would sound twice; and a field under the key of a site the tile
        // already emits would be one row of two sources.
        if let Some(point) = (points.iter()).find(|p| sources.holds_group(p.attribute.group_key)) {
            return Err(format!(
                "{tile:?}: the tile already holds pieces of the field {:016x}",
                point.attribute.group_key
            ));
        }
        for point in points {
            sources.push(point);
        }
        writer.add(tile, &sources.encode())?;
    }
    writer.finish()?;
    Ok(added)
}

#[cfg(test)]
#[path = "add_ranges_tests.rs"]
mod tests;
