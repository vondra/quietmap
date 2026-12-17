//! Bound footprint conversion memory by spilling the existing observation format, then sorting one square.
use crate::structures::observations::{self, Observation};
use anyhow::Result;
use std::path::Path;

pub struct Footprints {
    directory: tempfile::TempDir,
    year: String,
    rows: Vec<Vec<Observation>>,
    parts: Vec<usize>,
    buffered_bytes: usize,
    buffer_limit: usize,
}

impl Footprints {
    pub fn new(squares: usize, out: &Path, year: &str) -> Result<Self> {
        std::fs::create_dir_all(out)?;
        Ok(Self {
            directory: tempfile::Builder::new()
                .prefix(".footprints-")
                .tempdir_in(out)?,
            year: year.into(),
            rows: vec![Vec::new(); squares],
            parts: vec![0; squares],
            buffered_bytes: 0,
            // This is an I/O buffer budget, independent of world size and model values.
            buffer_limit: 64 * 1024 * 1024,
        })
    }

    pub fn push(&mut self, square: usize, row: Observation) -> Result<()> {
        self.buffered_bytes +=
            std::mem::size_of::<Observation>() + row.geometry.as_ref().map_or(0, Vec::len);
        self.rows[square].push(row);
        if self.buffered_bytes >= self.buffer_limit {
            self.flush()?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        for (square, rows) in self.rows.iter_mut().enumerate() {
            if rows.is_empty() {
                continue;
            }
            let path = self
                .directory
                .path()
                .join(format!("{square}/{}.arrow", self.parts[square]));
            observations::write(&path, rows, &self.year)?;
            self.parts[square] += 1;
            // Release capacities too: sparse squares must not retain the world's peak buffers.
            *rows = Vec::new();
        }
        self.buffered_bytes = 0;
        Ok(())
    }

    pub fn take(&mut self, square: usize) -> Result<Vec<Observation>> {
        let mut rows = Vec::new();
        for part in 0..self.parts[square] {
            let path = self.directory.path().join(format!("{square}/{part}.arrow"));
            rows.extend(observations::read(&path, &self.year)?);
            std::fs::remove_file(path)?;
        }
        self.parts[square] = 0;
        // Stable degree ordering retains publisher order within a degree across spill boundaries.
        rows.sort_by_key(|row| [row.latitude.floor() as i16, row.longitude.floor() as i16]);
        Ok(rows)
    }
}

#[cfg(test)]
#[path = "footprint_spool_tests.rs"]
mod tests;
