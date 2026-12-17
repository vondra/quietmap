//! Prepared spatial inputs retain the r260924 z9 interchange layout:
//! square paths, Arrow tables, the z30 grid and the one-arc-second raster windows.

use std::path::{Path, PathBuf};
use tiles::terrain::{NODES_PER_DEGREE, Window};

pub use crate::arrow_io::{Table, cell, column, positive, require_stamp, text};
pub use crate::geodesy::{
    Z30_QUANTUM_M, degrees_to_z30, z30_corner_degrees, z30_corner_mercator_m, z30_to_global,
};
pub use tiles::square::{SQUARES_PER_AXIS, Square};

/// The dev4 prepared tree (`z9/<x>/<y>/*.arrow`) and its raster tree (`z9/<x>/<y>/*.u8|u16le`).
pub struct Dev4 {
    pub prepared: PathBuf,
    pub rasters: PathBuf,
}

impl Dev4 {
    pub fn prepared_file(&self, square: Square, name: &str) -> PathBuf {
        self.prepared
            .join("z9")
            .join(square.x.to_string())
            .join(square.y.to_string())
            .join(name)
    }

    pub fn raster_file(&self, square: Square, name: &str) -> PathBuf {
        self.rasters
            .join("z9")
            .join(square.x.to_string())
            .join(square.y.to_string())
            .join(name)
    }

    /// A prepared Arrow table, or `None` when the square has no such file.
    pub fn table(&self, square: Square, name: &str) -> Result<Option<Table>, String> {
        crate::arrow_io::read_table(&self.prepared_file(square, name), None)
    }

    /// A prepared Arrow table projecting only `columns`, or `None` when the square has no such file.
    pub fn table_columns(
        &self,
        square: Square,
        name: &str,
        columns: &[&str],
    ) -> Result<Option<Table>, String> {
        crate::arrow_io::read_table(&self.prepared_file(square, name), Some(columns))
    }

    /// The square's country (ISO 3166 alpha-2, little-endian) from dev4's 13-byte
    /// `square-country-city.bin` (Morton id u64, continent u8, country u16, city u16): the country
    /// at its centre, else the most of its interior; 0 when unknown or the square has no record.
    pub fn square_country(&self, square: Square) -> Result<u16, String> {
        let path = self.prepared_file(square, "square-country-city.bin");
        match std::fs::read(&path) {
            Ok(bytes) if bytes.len() == 13 => Ok(u16::from_le_bytes([bytes[9], bytes[10]])),
            Ok(bytes) => Err(format!("{}: {} bytes, not 13", path.display(), bytes.len())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }
}

pub fn read_table(path: &Path) -> Result<Option<Table>, String> {
    crate::arrow_io::read_table(path, None)
}

/// dev4's node window of a z9 square: floor/ceil node edges, the polar rows reaching +-90 deg.
pub fn z9_raster_window(square: Square) -> Window {
    let axis = i64::from(SQUARES_PER_AXIS);
    let longitude_nodes = 360 * i64::from(NODES_PER_DEGREE);
    let west = i64::from(square.x) * longitude_nodes / axis - longitude_nodes / 2;
    let east =
        ((i64::from(square.x) + 1) * longitude_nodes + axis - 1) / axis - longitude_nodes / 2;
    let edge_latitude_nodes = |y: u32| {
        let mercator =
            std::f64::consts::PI * (1.0 - 2.0 * f64::from(y) / f64::from(SQUARES_PER_AXIS));
        mercator.sinh().atan().to_degrees() * f64::from(NODES_PER_DEGREE)
    };
    let pole = 90 * NODES_PER_DEGREE;
    let north = if square.y == 0 {
        pole
    } else {
        edge_latitude_nodes(square.y).ceil() as i32
    };
    let south = if square.y == SQUARES_PER_AXIS - 1 {
        -pole
    } else {
        edge_latitude_nodes(square.y + 1).floor() as i32
    };
    Window {
        north_node: north,
        west_node: west as i32,
        rows: (north - south + 1) as u32,
        columns: (east - west + 1) as u32,
    }
}

#[cfg(test)]
#[path = "dev4_tests.rs"]
mod tests;
