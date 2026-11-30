//! Values kept at a lattice of the square's block corners, only at the points that are needed.

use crate::paint::Grid;
use rayon::prelude::*;

/// Values at the block corners every `spacing` pixels, where they are needed.
pub(crate) struct Lattice<T> {
    pixels: usize,
    spacing: usize,
    points: Vec<Option<T>>,
}

impl<T: Send> Lattice<T> {
    fn prepare(grid: Grid, spacing: usize, places: &[[f64; 2]]) -> (Self, Vec<usize>, Vec<bool>) {
        let lattice = Lattice {
            pixels: grid.pixels,
            spacing,
            points: Vec::new(),
        };
        let corners: Vec<usize> = grid.corner_indices(spacing).collect();
        let mut needed = vec![false; corners.len()];
        for &place in places {
            for at in lattice.around(place).0 {
                needed[at] = true;
            }
        }
        (lattice, corners, needed)
    }

    /// The lattice with a value at each of its points around one of `places` (pixel coordinates):
    /// `of` takes the point's place among the block corners and its own pixel coordinates.
    pub fn new(
        grid: Grid,
        spacing: usize,
        places: &[[f64; 2]],
        of: &(dyn Fn(usize, [f64; 2]) -> Result<T, String> + Sync),
    ) -> Result<Self, String> {
        let (mut lattice, corners, needed) = Self::prepare(grid, spacing, places);
        let side = grid.pixels / spacing + 1;
        lattice.points = (corners.into_par_iter().enumerate())
            .map(|(at, corner)| {
                if !needed[at] {
                    return Ok(None);
                }
                let place = [at % side, at / side].map(|along| (along * spacing) as f64);
                of(corner, place).map(Some)
            })
            .collect::<Result<_, String>>()?;
        Ok(lattice)
    }

    /// As [`Lattice::new`], evaluating needed `(lattice_index, corner_index)` entries in parallel
    /// batches of up to `batch_size`.
    pub fn new_batched(
        grid: Grid,
        spacing: usize,
        places: &[[f64; 2]],
        batch_size: usize,
        of: &(impl Fn(&[(usize, usize)]) -> Result<Vec<T>, String> + Sync),
    ) -> Result<Self, String> {
        let (mut lattice, corners, needed) = Self::prepare(grid, spacing, places);
        let active: Vec<_> = corners
            .iter()
            .copied()
            .enumerate()
            .filter(|&(i, _)| needed[i])
            .collect();
        let batches: Vec<Vec<_>> = active
            .par_chunks(batch_size.max(1))
            .map(|c| Ok(c.iter().map(|&(i, _)| i).zip(of(c)?).collect()))
            .collect::<Result<_, String>>()?;
        lattice.points = (0..corners.len()).map(|_| None).collect();
        for (at, value) in batches.into_iter().flatten() {
            lattice.points[at] = Some(value);
        }
        Ok(lattice)
    }

    /// The four lattice points around `place` and their weights there.
    fn around(&self, place: [f64; 2]) -> ([usize; 4], [f64; 4]) {
        let side = self.pixels / self.spacing + 1;
        let across = |along: f64| {
            let at = along / self.spacing as f64;
            let cell = (at as usize).min(side - 2);
            (cell, at - cell as f64)
        };
        let ((i, fx), (j, fy)) = (across(place[0]), across(place[1]));
        (
            [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(east, south)| (j + south) * side + i + east),
            [
                (1.0 - fx) * (1.0 - fy),
                fx * (1.0 - fy),
                (1.0 - fx) * fy,
                fx * fy,
            ],
        )
    }

    /// The four values around `place` with their weights there, on the stack.
    pub fn around_values(&self, place: [f64; 2]) -> [(&T, f64); 4] {
        let (around, weights) = self.around(place);
        std::array::from_fn(|index| {
            let value = self.points[around[index]].as_ref();
            (
                value.expect("a value at every needed lattice point"),
                weights[index],
            )
        })
    }

    /// The pixel coordinates of the points holding a value.
    pub fn places(&self) -> Vec<[f64; 2]> {
        let side = self.pixels / self.spacing + 1;
        (self.points.iter().enumerate())
            .filter(|(_, point)| point.is_some())
            .map(|(at, _)| [at % side, at / side].map(|along| (along * self.spacing) as f64))
            .collect()
    }
}
