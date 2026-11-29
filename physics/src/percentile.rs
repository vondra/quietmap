//! How a source's level varies in time (Kurze 1971, "Statistics of road traffic noise", J. Sound
//! Vib. 18): a line of emitters (vehicles on a road, trains on a track, flights along a path) placed
//! as a Poisson process at `rho` per metre and moving along it, heard at perpendicular distance `d`,
//! gives an intensity `sum 1 / (d^2 + x_i^2)` whose distribution, normalised by its mean, depends on
//! `lambda = rho d` alone: the mean number of emitters within one distance of the closest point.
//! A dense road (`lambda` of tens) hums; a car every half hour 4 m away (`lambda` of 1e-4) is
//! silence but for its pass-by. The quantiles are tabulated once (a seeded simulation below
//! `lambda` = 10, the normal limit above) and sampled by inverse transform; above the table's last
//! quantile a sparse line's loudest moments are its nearest emitter passing, in closed form, so the
//! rare passes keep their energy (a line of `lambda` 1e-4 held a tenth of its mean without them).

/// Tabulated `lambda` from 1e-4 upwards, [`STEPS_PER_DECADE`] a decade up to [`SIMULATED_LAMBDA_MAX`].
pub const LAMBDA_MIN: f64 = 1e-4;
pub const STEPS_PER_DECADE: f64 = 8.0;
/// Above this the intensity is normal: mean 1, standard deviation `1 / sqrt(2 pi lambda)`.
pub const SIMULATED_LAMBDA_MAX: f64 = 10.0;
/// Quantiles per table row: the intensity at probabilities `(k + 0.5) / QUANTILES`.
pub const QUANTILES: usize = 100;
/// Table rows: `lambda` = LAMBDA_MIN * 10^(row / STEPS_PER_DECADE).
pub const ROWS: usize = 41;

/// The tabulated quantiles (`percentile_table.rs`, written by the ignored test
/// `writes_the_table`: 20,000 seeded samples a row, up to a million for sparse lines, over at least
/// 200 distances of line each side, each value the shortest decimal that reads back as its `f32`).
static TABLE: [[f32; QUANTILES]; ROWS] = include!("percentile_table.rs");

/// The standard normal quantile at probability `p` (Acklam's approximation, 1e-9 relative).
fn normal_quantile(p: f64) -> f64 {
    const A: [f64; 6] = [
        -3.969683028665376e1,
        2.209460984245205e2,
        -2.759285104469687e2,
        1.38357751867269e2,
        -3.066479806614716e1,
        2.506628277459239,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e1,
        1.615858368580409e2,
        -1.556989798598866e2,
        6.680131188771972e1,
        -1.328068155288572e1,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-3,
        -3.223964580411365e-1,
        -2.400758277161838,
        -2.549671010366478,
        4.374664141464968,
        2.938163982698783,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-3,
        3.224671290700398e-1,
        2.445134137142996,
        3.754408661907416,
    ];
    let tail = |q: f64| {
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    };
    if p < 0.02425 {
        tail((-2.0 * p.ln()).sqrt())
    } else if p > 1.0 - 0.02425 {
        -tail((-2.0 * (1.0 - p).ln()).sqrt())
    } else {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    }
}

/// The intensity, relative to its mean, of a sparse line's nearest emitter passing that is exceeded
/// with probability `1 - p` (`ln_p` its logarithm): an emitter within `s` distances of the closest
/// point, which happens with probability `1 - exp(-2 lambda s)`, gives `1 / (lambda pi (1 + s^2))`
/// (the simulation's own law; its L10 emitter is 0.105 / (2 lambda) away).
fn passing_intensity(lambda: f64, ln_p: f64) -> f64 {
    let s = -ln_p / (2.0 * lambda);
    1.0 / (lambda * std::f64::consts::PI * (1.0 + s * s))
}

/// A dense line's intensity relative to its mean at the standard normal quantile `normal`.
fn normal_intensity(lambda: f64, normal: f64) -> f64 {
    let deviation = 1.0 / (2.0 * std::f64::consts::PI * lambda).sqrt();
    (1.0 + deviation * normal).max(0.0)
}

/// The table's row at or below `lambda` and the fraction of the way to the next.
fn table_position(lambda: f64) -> (usize, f64) {
    let position = ((lambda / LAMBDA_MIN).log10() * STEPS_PER_DECADE).clamp(0.0, (ROWS - 1) as f64);
    (position.floor() as usize, position.fract())
}

/// The quantile at or below probability `p` (at least the first) and the fraction of the way to
/// the next in the log of `1 - p`.
fn quantile_position(p: f64) -> (usize, f64) {
    let p = p.max(probability(0));
    let k = ((p * QUANTILES as f64 - 0.5).floor() as usize).min(QUANTILES - 2);
    let t = ((1.0 - p).ln() - (1.0 - probability(k)).ln())
        / ((1.0 - probability(k + 1)).ln() - (1.0 - probability(k)).ln());
    (k, t)
}

/// The log intensity of table row `row` at a quantile position ([`quantile_position`]).
fn log_quantile(row: usize, (k, t): (usize, f64)) -> f64 {
    let values = &TABLE[row];
    let (here, next) = (
        f64::from(values[k]).max(1e-30).ln(),
        f64::from(values[k + 1]).max(1e-30).ln(),
    );
    here + t * (next - here)
}

/// The intensity between two rows' log intensities, `fraction` of the way (in log intensity).
fn between_rows(low: f64, high: f64, fraction: f64) -> f64 {
    (low + fraction * (high - low)).exp()
}

/// The probability of quantile `k` of a table row (the last's, `QUANTILES - 1`, is where a sparse
/// line's passing takes over).
pub fn probability(k: usize) -> f64 {
    (k as f64 + 0.5) / QUANTILES as f64
}

/// The intensity, relative to its mean, that a line source of `lambda` stays below with
/// probability `p` (0 < p < 1); `lambda` infinite is a steady source (always 1). Between quantiles
/// the log intensity is linear in the log of `1 - p` (a sparse line's upper quantiles fall as a
/// power of it: interpolated linearly, lambda 1e-4's 0.99 quantile read 3.6 times too high); above
/// the last one the table goes on as its nearest emitter's passing over the others held at the
/// last quantile (added, so that the noise of the simulated last quantile stays in its own 0.5 %
/// of the time: scaled with it, it moved lambda 7.5e-4's mean 10 %).
pub fn relative_intensity(lambda: f64, p: f64) -> f64 {
    if !lambda.is_finite() {
        return 1.0;
    }
    // No emitters (a count rounded to none): its rare passes lie beyond any draw.
    if lambda <= 0.0 {
        return 0.0;
    }
    let (bottom, top) = (probability(0), probability(QUANTILES - 1));
    if lambda >= SIMULATED_LAMBDA_MAX {
        return normal_intensity(lambda, normal_quantile(p.clamp(bottom, top)));
    }
    if p > top {
        return relative_intensity(lambda, top) + passing_intensity(lambda, p.ln())
            - passing_intensity(lambda, top.ln());
    }
    // Sparser than the table, a line's nearest emitters lie about 1 / lambda distances away and
    // its intensity, relative to its mean, is in proportion to lambda below the last quantile.
    if lambda < LAMBDA_MIN {
        return lambda / LAMBDA_MIN * relative_intensity(LAMBDA_MIN, p);
    }
    let (row, fraction) = table_position(lambda);
    let position = quantile_position(p);
    between_rows(
        log_quantile(row, position),
        log_quantile((row + 1).min(ROWS - 1), position),
        fraction,
    )
}

/// [`relative_intensity`] at fixed probabilities, all that does not depend on lambda read once
/// (each probability's normal quantile, logarithm and log intensity on every row of the table): a
/// line's intensities at a hundred probabilities cost an exponential each, not seven logarithms.
pub struct AtProbabilities(Vec<AtProbability>);

/// A probability's part of [`relative_intensity`]: its standard normal quantile (a dense line), its
/// logarithm (a sparse line's passing above the table) and, within the table, its log intensity
/// on every row.
struct AtProbability {
    normal: f64,
    ln_p: f64,
    rows: Option<[f64; ROWS]>,
}

/// Intermediate representation shared by [`AtProbabilities::relative_intensities`] and
/// [`AtProbabilities::relative_levels_db`] so every regime branch lives in one place.
enum AtValue {
    One,
    Zero,
    Linear(f64),
    /// Sparse line below `LAMBDA_MIN`: intensity is `lambda / LAMBDA_MIN * exp(log)`.
    SparseLog(f64),
    /// Tabulated quantile: intensity is `exp(log)`.
    Log(f64),
}

impl AtProbabilities {
    pub fn new(probabilities: &[f64]) -> Self {
        let (bottom, top) = (probability(0), probability(QUANTILES - 1));
        AtProbabilities(
            probabilities
                .iter()
                .map(|&p| AtProbability {
                    normal: normal_quantile(p.clamp(bottom, top)),
                    ln_p: p.ln(),
                    rows: (p <= top).then(|| {
                        let position = quantile_position(p);
                        std::array::from_fn(|row| log_quantile(row, position))
                    }),
                })
                .collect(),
        )
    }

    /// Each probability's parts as a port of this function reads them: its standard normal
    /// quantile, its logarithm and, within the table, its log intensity on every row.
    pub fn parts(&self) -> impl Iterator<Item = (f64, f64, Option<&[f64; ROWS]>)> + '_ {
        (self.0.iter()).map(|at| (at.normal, at.ln_p, at.rows.as_ref()))
    }

    /// Single regime walk shared by [`Self::relative_intensities`] and [`Self::relative_levels_db`].
    fn eval_at(&self, lambda: f64) -> impl Iterator<Item = AtValue> + '_ {
        let top = probability(QUANTILES - 1);
        let (row, fraction) = table_position(lambda);
        let next_row = (row + 1).min(ROWS - 1);
        let (at_top, passing_top) =
            if lambda.is_finite() && lambda > 0.0 && lambda < SIMULATED_LAMBDA_MAX {
                (
                    relative_intensity(lambda, top),
                    passing_intensity(lambda, top.ln()),
                )
            } else {
                (0.0, 0.0)
            };
        self.0.iter().map(move |at| {
            if !lambda.is_finite() {
                return AtValue::One;
            }
            if lambda <= 0.0 {
                return AtValue::Zero;
            }
            if lambda >= SIMULATED_LAMBDA_MAX {
                return AtValue::Linear(normal_intensity(lambda, at.normal));
            }
            let Some(rows) = &at.rows else {
                return AtValue::Linear(at_top + passing_intensity(lambda, at.ln_p) - passing_top);
            };
            if lambda < LAMBDA_MIN {
                return AtValue::SparseLog(rows[0]);
            }
            AtValue::Log(rows[row] + fraction * (rows[next_row] - rows[row]))
        })
    }

    /// Each probability's `10 * log10(relative_intensity)` (dB, `-inf` where 0) for a line of
    /// `lambda`, avoiding `exp()` followed by `log10()` on all tabulated quantiles.
    pub fn relative_levels_db(&self, lambda: f64) -> impl Iterator<Item = f64> + '_ {
        const TEN_OVER_LN_10: f64 = 10.0 / std::f64::consts::LN_10;
        let sparse_offset = if lambda > 0.0 && lambda < LAMBDA_MIN {
            10.0 * (lambda / LAMBDA_MIN).log10()
        } else {
            0.0
        };
        self.eval_at(lambda).map(move |value| match value {
            AtValue::One => 0.0,
            AtValue::Zero => f64::NEG_INFINITY,
            AtValue::Linear(v) if v > 0.0 => 10.0 * v.log10(),
            AtValue::Linear(_) => f64::NEG_INFINITY,
            AtValue::SparseLog(log) => sparse_offset + log * TEN_OVER_LN_10,
            AtValue::Log(log) => log * TEN_OVER_LN_10,
        })
    }

    /// Each probability's [`relative_intensity`] for a line of `lambda`, the same to the bit.
    pub fn relative_intensities(&self, lambda: f64) -> impl Iterator<Item = f64> + '_ {
        self.eval_at(lambda).map(move |value| match value {
            AtValue::One => 1.0,
            AtValue::Zero => 0.0,
            AtValue::Linear(v) => v,
            AtValue::SparseLog(log) => lambda / LAMBDA_MIN * log.exp(),
            AtValue::Log(log) => log.exp(),
        })
    }
}

#[cfg(test)]
#[path = "percentile_tests.rs"]
mod tests;
