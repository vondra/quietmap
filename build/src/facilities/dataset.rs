//! Completed facility inputs are tied to their manifest and explicitly list every prepared square.

use super::{
    fingerprint::classified_inputs,
    prepare::Receipt,
    records::{self, Facility},
};
use crate::{
    dev4::Square,
    year::{Kind, YearInputs},
};
use std::{collections::BTreeSet, path::PathBuf};

pub struct Dataset {
    root: PathBuf,
    year: String,
    input_hash: String,
    squares: BTreeSet<[u32; 2]>,
}

impl Dataset {
    pub fn open(inputs: &YearInputs) -> Result<Self, String> {
        let root = inputs.required(Kind::Facilities)?;
        let receipt: Receipt = serde_json::from_slice(
            &std::fs::read(root.join("complete.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if receipt.year != inputs.manifest.year
            || receipt.input_sha256 != classified_inputs(inputs).map_err(|e| e.to_string())?
        {
            return Err("facility inputs belong to another year manifest".into());
        }
        if receipt.squares.is_empty() || receipt.squares.iter().any(|s| s[0] >= 512 || s[1] >= 512)
        {
            return Err("invalid facility square inventory".into());
        }
        Ok(Self {
            root: root.into(),
            year: receipt.year,
            input_hash: receipt.input_sha256,
            squares: receipt.squares.into_iter().collect(),
        })
    }
    pub fn rows(&self, square: Square, role: u8) -> Result<Vec<Facility>, String> {
        self.read(square, (Some(role), None))
    }

    /// The industrial rows of one source type in every prepared square: what is decided for a
    /// whole site wherever its parts lie (a military field's shots).
    pub fn industrial_rows_of_type(&self, source_type: u8) -> Result<Vec<Facility>, String> {
        use rayon::prelude::*;
        let squares: Vec<Square> = (self.squares.iter())
            .map(|&[x, y]| Square { x, y })
            .collect();
        let rows = squares
            .par_iter()
            .map(|&square| {
                let found = records::holds_source_type(&self.path(square), source_type)
                    .map_err(|error| error.to_string())?;
                if found {
                    self.read(square, (Some(records::INDUSTRY), Some(source_type)))
                } else {
                    Ok(Vec::new())
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(rows.into_iter().flatten().collect())
    }

    fn path(&self, square: Square) -> PathBuf {
        (self.root.join("z9"))
            .join(square.x.to_string())
            .join(square.y.to_string())
            .join("facilities.arrow")
    }

    fn read(
        &self,
        square: Square,
        wanted: (Option<u8>, Option<u8>),
    ) -> Result<Vec<Facility>, String> {
        if !self.squares.contains(&[square.x, square.y]) {
            return Err(format!("facility square not prepared: {square:?}"));
        }
        records::read(&self.path(square), &self.year, &self.input_hash, wanted)
            .map_err(|e| e.to_string())
    }

    pub fn require_source_context(&self, squares: &[Square]) -> Result<(), String> {
        for target in squares {
            for square in target
                .with_neighbours()
                .into_iter()
                .flat_map(Square::with_neighbours)
            {
                if !self.squares.contains(&[square.x, square.y]) {
                    return Err(format!(
                        "facilities for sources need a two-square halo: {square:?} is not prepared"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "dataset_tests.rs"]
mod tests;
