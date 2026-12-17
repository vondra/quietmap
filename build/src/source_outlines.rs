//! Mapped industrial boundaries, indexed by the source's id for display when its popup row opens.

use crate::dev4::{Square, z30_corner_degrees};
use crate::sources::industry::read_rows;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

fn ring_coordinates(ring: &[(i32, i32)], reference_lon: Option<f64>) -> Option<Vec<[f64; 2]>> {
    let mut coordinates: Vec<[f64; 2]> = ring
        .iter()
        .map(|&(x, y)| {
            let (lat, lon) = z30_corner_degrees(x, y);
            [lon, lat]
        })
        .collect();
    coordinates.dedup();
    let first = *coordinates.first()?;
    if coordinates.last() != Some(&first) {
        coordinates.push(first);
    }
    if coordinates.len() < 4 {
        return None;
    }
    let anchor = reference_lon.unwrap_or(first[0]);
    for point in &mut coordinates {
        point[0] += ((anchor - point[0]) / 360.0).round() * 360.0;
    }
    Some(coordinates)
}

/// The complete input polygon (outer ring plus any inner holes) as GeoJSON, closed and continuous
/// across the antimeridian.
fn geometry(ring: &[(i32, i32)], holes: &[Vec<(i32, i32)>]) -> Option<Value> {
    let outer = ring_coordinates(ring, None)?;
    let anchor = outer[0][0];
    let mut rings = vec![outer];
    for hole in holes {
        if let Some(coords) = ring_coordinates(hole, Some(anchor)) {
            rings.push(coords);
        }
    }
    Some(json!({"type": "Polygon", "coordinates": rings}))
}

/// One display database per year, made from the same industrial input as the sound sources.
/// Repeated copies of a ring are kept once; distinct parts of one source keep their whole rings.
pub fn build(
    facilities: &crate::facilities::Dataset,
    military: &crate::source_tables::Ranges,
    squares: &[Square],
    out: &Path,
) -> Result<(), String> {
    let partial = out.with_extension("sqlite.partial");
    for path in [out, partial.as_path()] {
        if path.exists() {
            return Err(format!("outline output already exists: {}", path.display()));
        }
    }
    let mut database = Connection::open(&partial).map_err(|error| error.to_string())?;
    database
        .execute_batch(
            // Larger pages keep common rings inline instead of in mostly empty overflow pages.
            "PRAGMA page_size=16384;
             CREATE TABLE outlines (id TEXT NOT NULL, geometry TEXT NOT NULL,
                        PRIMARY KEY (id, geometry)) WITHOUT ROWID;",
        )
        .map_err(|error| error.to_string())?;
    let transaction = database.transaction().map_err(|error| error.to_string())?;
    let mut read = 0usize;
    let mut written = 0usize;
    {
        let mut insert = transaction
            .prepare("INSERT OR IGNORE INTO outlines (id, geometry) VALUES (?1, ?2)")
            .map_err(|error| error.to_string())?;
        for &square in squares {
            let rows = read_rows(facilities, military, square)?;
            read += rows.len();
            for row in rows {
                if let Some(geometry) = geometry(&row.ring, &row.holes) {
                    written += insert
                        .execute([format!("{:016x}", row.group_key()), geometry.to_string()])
                        .map_err(|error| error.to_string())?;
                }
            }
        }
    }
    transaction.commit().map_err(|error| error.to_string())?;
    database.close().map_err(|(_, error)| error.to_string())?;
    std::fs::rename(&partial, out).map_err(|error| error.to_string())?;
    eprintln!("source outlines: {read} input rows, {written} distinct rings");
    Ok(())
}

#[cfg(test)]
#[path = "source_outlines_tests.rs"]
mod tests;
