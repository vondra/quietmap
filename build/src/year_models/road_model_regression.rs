//! Weighted least squares by normal equations, every country weighed alike, for the road-model fits.

use std::collections::BTreeMap;

/// A country enters a fit, weighing as much as any other, with at least this many counted rows
/// (the 2026 fit's threshold for a country held out). A city's few counted streets are its busy
/// ones: on the 2026 counts, 43 to 449 rows of Luxembourg's, Czechia's and Ireland's city sets
/// read 6 to 8 dB off the unclassified law and turned its slope negative.
pub(crate) const MINIMUM_COUNTRY_ROWS: usize = 500;

/// The normal equations `X'WX b = X'Wy` of a weighted least-squares fit, accumulated row by row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NormalEquations {
    size: usize,
    xtx: Vec<f64>,
    xty: Vec<f64>,
}

impl NormalEquations {
    pub(crate) fn new(size: usize) -> Self {
        Self {
            size,
            xtx: vec![0.0; size * size],
            xty: vec![0.0; size],
        }
    }

    pub(crate) fn add(&mut self, x: &[f64], y: f64, weight: f64) {
        debug_assert_eq!(x.len(), self.size);
        for (i, &xi) in x.iter().enumerate().filter(|(_, xi)| **xi != 0.0) {
            self.xty[i] += weight * xi * y;
            for (j, &xj) in x.iter().enumerate() {
                self.xtx[i * self.size + j] += weight * xi * xj;
            }
        }
    }

    /// The equations without the rows of `part` (a country held out).
    pub(crate) fn without(&self, part: &Self) -> Self {
        Self {
            size: self.size,
            xtx: self.xtx.iter().zip(&part.xtx).map(|(a, b)| a - b).collect(),
            xty: self.xty.iter().zip(&part.xty).map(|(a, b)| a - b).collect(),
        }
    }

    /// The weight behind column `column`: its weighted sum of squares.
    pub(crate) fn support(&self, column: usize) -> f64 {
        self.xtx[column * (self.size + 1)]
    }

    /// The weighted mean of `y` over the rows of an indicator column, `None` without such rows.
    pub(crate) fn indicator_mean(&self, column: usize) -> Option<f64> {
        let weight = self.support(column);
        (weight > SUPPORT_TOLERANCE).then(|| self.xty[column] / weight)
    }

    /// The coefficients; a column no row informs takes zero. `None` when the equations are
    /// singular in the informed columns.
    pub(crate) fn solve(&self) -> Option<Vec<f64>> {
        let n = self.size;
        let informed: Vec<usize> = (0..n)
            .filter(|&i| self.support(i) > SUPPORT_TOLERANCE)
            .collect();
        let m = informed.len();
        let mut a: Vec<f64> = informed
            .iter()
            .flat_map(|&i| informed.iter().map(move |&j| (i, j)))
            .map(|(i, j)| self.xtx[i * n + j])
            .collect();
        let mut b: Vec<f64> = informed.iter().map(|&i| self.xty[i]).collect();
        // Gaussian elimination with partial pivoting; a pivot vanishing against its column's
        // scale is a singular design.
        for k in 0..m {
            let pivot =
                (k..m).max_by(|&p, &q| a[p * m + k].abs().total_cmp(&a[q * m + k].abs()))?;
            let scale = self.support(informed[k]).max(SUPPORT_TOLERANCE);
            if a[pivot * m + k].abs() <= 1e-10 * scale {
                return None;
            }
            if pivot != k {
                for j in 0..m {
                    a.swap(k * m + j, pivot * m + j);
                }
                b.swap(k, pivot);
            }
            for r in k + 1..m {
                let factor = a[r * m + k] / a[k * m + k];
                for j in k..m {
                    a[r * m + j] -= factor * a[k * m + j];
                }
                b[r] -= factor * b[k];
            }
        }
        let mut solution = vec![0.0; m];
        for k in (0..m).rev() {
            let known: f64 = (k + 1..m).map(|j| a[k * m + j] * solution[j]).sum();
            solution[k] = (b[k] - known) / a[k * m + k];
        }
        let mut coefficients = vec![0.0; n];
        for (k, &i) in informed.iter().enumerate() {
            coefficients[i] = solution[k];
        }
        coefficients
            .iter()
            .all(|c| c.is_finite())
            .then_some(coefficients)
    }
}

/// A column with less weight than this is uninformed (weights of a country sum to one).
const SUPPORT_TOLERANCE: f64 = 1e-12;

/// Each row's weight: its length over its country's length, every country with at least
/// [`MINIMUM_COUNTRY_ROWS`] rows weighing one, others none.
pub(crate) fn country_weights(rows: &[([u8; 2], f64)]) -> Vec<f64> {
    let mut countries: BTreeMap<[u8; 2], (usize, f64)> = BTreeMap::new();
    for &(country, length) in rows {
        let entry = countries.entry(country).or_default();
        entry.0 += 1;
        entry.1 += length;
    }
    rows.iter()
        .map(|(country, length)| match countries[country] {
            (count, total) if count >= MINIMUM_COUNTRY_ROWS && total > 0.0 => length / total,
            _ => 0.0,
        })
        .collect()
}

/// The value below which `quantile` of the weight lies (the lower one at a tie).
pub(crate) fn weighted_quantile(values: &[(f64, f64)], quantile: f64) -> Option<f64> {
    let mut sorted: Vec<(f64, f64)> = values.iter().copied().filter(|v| v.1 > 0.0).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let target = quantile * sorted.iter().map(|v| v.1).sum::<f64>();
    let mut cumulative = 0.0;
    for (value, weight) in sorted {
        cumulative += weight;
        if cumulative >= target {
            return Some(value);
        }
    }
    None
}

/// A natural-log error in decibels.
pub(crate) fn log_error_db(error: f64) -> f64 {
    error.abs() * 10.0 / std::f64::consts::LN_10
}

/// A coefficient as the table stores it: four decimals, far below the fit's own uncertainty.
pub(crate) fn rounded(value: f64) -> f64 {
    (value * 1e4).round() / 1e4
}

#[cfg(test)]
#[path = "road_model_regression_tests.rs"]
mod tests;
