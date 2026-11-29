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
    /// The lattice with a value at each of its points around one of `places` (pixel coordinates):
    /// `of` takes the point's place among the block corners and its own pixel coordinates.
    pub fn new(
        grid: Grid,
        spacing: usize,
        places: &[[f64; 2]],
        of: &(dyn Fn(usize, [f64; 2]) -> Result<T, String> + Sync),
    ) -> Result<Self, String> {
        let mut lattice = Lattice {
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
        let side = grid.pixels / spacing + 1;
        lattice.points = (corners.into_par_iter().zip(needed).enumerate())
            .map(|(at, (corner, needed))| {
                let place = [at % side, at / side].map(|along| (along * spacing) as f64);
                needed.then(|| of(corner, place)).transpose()
            })
            .collect::<Result<_, String>>()?;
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

    /// The values around `place` with their weights there.
    pub fn at(&self, place: [f64; 2]) -> impl Iterator<Item = (&T, f64)> {
        let (around, weights) = self.around(place);
        (around.into_iter().zip(weights)).map(|(at, weight)| {
            let value = self.points[at].as_ref();
            (
                value.expect("a value at every needed lattice point"),
                weight,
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
