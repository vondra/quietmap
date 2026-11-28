//! HM3 tile streams and the atomic square bundles the painter writes.

use crate::exact::LAYERS;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use tiles::sources::Layer;

pub use crate::hm3_square::{PaintedSquare, painted, read_nden, verify, write};
pub use tiles::hm3::{HEADER, Metric, TILE_PX, decode_metric_tile, paeth_prediction};
// Quality 10 preserves every cell with less encoding work than 11, at the cost of larger streams.
const NDEN_BROTLI_QUALITY: u8 = 10;
// Lden uses quality 9: the same cells for much less of the painter's processor, which bounds the run.
const LDEN_BROTLI_QUALITY: u8 = 9;
// This is the smallest window that retains every possible within-tile match.
const BROTLI_WINDOW_LOG2: u8 = 19;

pub fn layer_names() -> [&'static str; LAYERS + 1] {
    std::array::from_fn(|number| {
        if number < LAYERS {
            Layer::ALL[number].name()
        } else {
            "total"
        }
    })
}

pub fn square_path(out: &Path, zoom: u32, square: (u32, u32)) -> PathBuf {
    out.join(zoom.to_string())
        .join((square.0 / 8).to_string())
        .join((square.1 / 8).to_string())
        .join(format!("{}_{}.hm3", square.0, square.1))
}

pub(crate) fn tiles_per_side(zoom: u32) -> Result<usize, String> {
    match zoom {
        12 | 13 => Ok(1 << (zoom - 12)),
        _ => Err("the painted zoom is 12 or 13".into()),
    }
}

pub(crate) fn encode_metric_tile(
    cells: &[u8],
    layer: usize,
    metric: Metric,
) -> Result<Vec<u8>, String> {
    if cells.len() != TILE_PX * TILE_PX || layer > LAYERS {
        return Err("not one layer's 512 by 512 cells".into());
    }
    let mut predicted = Vec::with_capacity(HEADER.len() + 1 + cells.len());
    predicted.extend_from_slice(&metric.header());
    predicted.push(layer as u8);
    for (at, &cell) in cells.iter().enumerate() {
        predicted.push(cell.wrapping_sub(paeth_prediction(cells, at)));
    }
    // Google's C encoder: at quality 11 it takes half to three quarters of the Rust port's time on
    // painted tiles, its streams within 0.1 % of the port's bytes (2026-10-21).
    let encoder = (brotlic::BrotliEncoderOptions::new())
        .quality(
            brotlic::Quality::new(match metric {
                Metric::Nden => NDEN_BROTLI_QUALITY,
                Metric::Lden => LDEN_BROTLI_QUALITY,
            })
            .map_err(|e| e.to_string())?,
        )
        .window_size(brotlic::WindowSize::new(BROTLI_WINDOW_LOG2).map_err(|e| e.to_string())?)
        .build()
        .map_err(|e| e.to_string())?;
    let mut encoded = brotlic::CompressorWriter::with_encoder(encoder, Vec::new());
    encoded.write_all(&predicted).map_err(|e| e.to_string())?;
    encoded.into_inner().map_err(|e| e.to_string())
}

fn listed(path: &Path) -> Result<Vec<PathBuf>, String> {
    std::fs::read_dir(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .map(|entry| entry.map(|e| e.path()).map_err(|e| e.to_string()))
        .collect()
}

/// The squares of one bundle directory's files.
fn squares_of(
    out: &Path,
    zoom: u32,
    directory: &Path,
    squares: &mut BTreeSet<(u32, u32)>,
) -> Result<(), String> {
    for path in listed(directory)? {
        if let Some((x, y)) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".hm3"))
            .and_then(|name| name.split_once('_'))
            .and_then(|(x, y)| Some((x.parse::<u32>().ok()?, y.parse::<u32>().ok()?)))
        {
            if x >= 4096 || y >= 4096 || path != square_path(out, zoom, (x, y)) {
                return Err(format!("{}: not a canonical HM3 square", path.display()));
            }
            squares.insert((x, y));
        }
    }
    Ok(())
}

pub fn squares(out: &Path, zoom: u32) -> Result<BTreeSet<(u32, u32)>, String> {
    tiles_per_side(zoom)?;
    let mut squares = BTreeSet::new();
    for column in listed(&out.join(zoom.to_string()))? {
        for row in listed(&column)? {
            squares_of(out, zoom, &row, &mut squares)?;
        }
    }
    Ok(squares)
}

/// The painted squares with x in `columns` and y in `rows`, reading only their directories.
pub fn squares_within(
    out: &Path,
    zoom: u32,
    columns: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
) -> Result<BTreeSet<(u32, u32)>, String> {
    tiles_per_side(zoom)?;
    let mut squares = BTreeSet::new();
    for column in columns.start / 8..columns.end.div_ceil(8) {
        for row in rows.start / 8..rows.end.div_ceil(8) {
            let directory = out
                .join(zoom.to_string())
                .join(column.to_string())
                .join(row.to_string());
            if directory.is_dir() {
                squares_of(out, zoom, &directory, &mut squares)?;
            }
        }
    }
    squares.retain(|(x, y)| columns.contains(x) && rows.contains(y));
    Ok(squares)
}

#[cfg(test)]
#[path = "hm3_tests.rs"]
mod tests;
