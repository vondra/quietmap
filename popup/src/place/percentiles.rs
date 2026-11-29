//! Pilot-corrected ordered exceedance distribution for stratified building percentiles.
//!
//! Pilot and completed walls both compute distributions natively on the CLICK 0.5 dB grid, so
//! `pilot_all`, `pilot_sample`, and `full_sample` share one support with exact cancellation for
//! every distribution shape. Combining `G_hat[b] = (G_all[b] + (G_full[b] - G_sample[b])).clamp(0,
//! M_hat)` where `M_hat` is the corrected finite (non-silent) share `G_hat[0]`, projecting once
//! onto non-increasing curves via uniform-grid Pool Adjacent Violators (PAVA), and reading all
//! four percentiles in one reverse walk yields one ordered distribution (`L5 >= L10 >= L50 >= L90`).

use crate::distribution::{Distribution, EXCEEDED_TOLERANCE, LEVEL_MIN_DB};
use crate::percentiles::Percentiles;
use physics::bands::PERIODS;

/// One monotone non-increasing paired-difference exceedance curve on the CLICK level grid.
pub(crate) struct CorrectedDistribution<'a> {
    bin_db: f64,
    pilot_all: &'a [[f64; 2]],
    pilot_sample: &'a [[f64; 2]],
    full_sample: &'a [[f64; 2]],
    /// True when `pilot_sample` and `full_sample` match in every bin, so nothing was corrected and
    /// each bin's level reads directly as the census reader's without bin-edge clamping.
    unchanged: bool,
    /// Non-increasing PAVA blocks as `(sum_exceed, bin_count, last_bin)`.
    blocks: Vec<(f64, usize, usize)>,
}

impl<'a> CorrectedDistribution<'a> {
    /// Builds the ordered paired-difference exceedance curve on the shared CLICK grid and projects
    /// once via unweighted PAVA.
    pub(crate) fn of(
        pilot_all_dist: &'a Distribution,
        pilot_sample_dist: &'a Distribution,
        full_sample_dist: &'a Distribution,
    ) -> Self {
        let bin_db = full_sample_dist.bin_db();
        assert_eq!(pilot_all_dist.bin_db(), bin_db);
        assert_eq!(pilot_sample_dist.bin_db(), bin_db);
        let pilot_all = pilot_all_dist.raw_bins();
        let pilot_sample = pilot_sample_dist.raw_bins();
        let full_sample = full_sample_dist.raw_bins();
        let unchanged = pilot_sample == full_sample;
        let n = full_sample.len();

        let mut unclamped = vec![0.0; n];
        let (mut g_all, mut g_sample, mut g_full) = (0.0, 0.0, 0.0);
        for bin in (0..n).rev() {
            g_all += pilot_all[bin][0];
            g_sample += pilot_sample[bin][0];
            g_full += full_sample[bin][0];
            unclamped[bin] = g_all + (g_full - g_sample);
        }

        let m_hat = unclamped.first().copied().unwrap_or(0.0).clamp(0.0, 1.0);
        if m_hat <= 0.0 {
            return Self {
                bin_db,
                pilot_all,
                pilot_sample,
                full_sample,
                unchanged,
                blocks: Vec::new(),
            };
        }

        // Uniform-grid non-increasing PAVA: adjacent blocks merge when the left average falls
        // below the right average.
        let mut blocks: Vec<(f64, usize, usize)> = Vec::with_capacity(n);
        for (bin, &val) in unclamped.iter().enumerate() {
            let clamped = val.clamp(0.0, m_hat);
            blocks.push((clamped, 1, bin));
            while blocks.len() >= 2 {
                let m = blocks.len();
                let (prev_s, prev_c, _) = blocks[m - 2];
                let (curr_s, curr_c, curr_end) = blocks[m - 1];
                if prev_s * (curr_c as f64) < curr_s * (prev_c as f64) {
                    blocks.pop();
                    let prev = blocks.last_mut().unwrap();
                    prev.0 += curr_s;
                    prev.1 += curr_c;
                    prev.2 = curr_end;
                } else {
                    break;
                }
            }
        }
        Self {
            bin_db,
            pilot_all,
            pilot_sample,
            full_sample,
            unchanged,
            blocks,
        }
    }

    /// Paired intensity level (dB) of `bin`. When nothing was corrected (`unchanged`), returns the
    /// census bin mean directly; otherwise clamps to the bin's own edges (`<= hi_edge` on
    /// open-ended bin 0, `>= lo_edge` on the top bin) so higher bins never return lower levels.
    fn level_of_bin(&self, bin: usize) -> f64 {
        let [all_m, all_w] = self.pilot_all[bin];
        let [sample_m, sample_w] = self.pilot_sample[bin];
        let [full_m, full_w] = self.full_sample[bin];
        let m_hat = all_m + (full_m - sample_m);
        let w_hat = all_w + (full_w - sample_w);
        let raw_db = if m_hat > 0.0 && w_hat > 0.0 {
            10.0 * (w_hat / m_hat).log10()
        } else if all_m + full_m > 0.0 && all_w + full_w > 0.0 {
            10.0 * ((all_w + full_w) / (all_m + full_m)).log10()
        } else {
            LEVEL_MIN_DB + (bin as f64) * self.bin_db
        };
        if self.unchanged {
            return raw_db;
        }
        let lo_edge = LEVEL_MIN_DB + (bin as f64 - 0.5) * self.bin_db;
        let hi_edge = lo_edge + self.bin_db;
        if bin == 0 {
            raw_db.min(hi_edge)
        } else if bin + 1 == self.pilot_all.len() {
            raw_db.max(lo_edge)
        } else {
            raw_db.clamp(lo_edge, hi_edge)
        }
    }

    /// Levels (dB, `-inf` where silence is) exceeded 5, 10, 50 and 90 % of the time, read in one
    /// reverse walk through the non-increasing PAVA blocks using [`EXCEEDED_TOLERANCE`].
    pub(crate) fn quartiles(&self) -> [f64; 4] {
        const TARGETS: [f64; 4] = [0.05, 0.10, 0.50, 0.90];
        let mut out = [f64::NEG_INFINITY; 4];
        let mut next = 0usize;
        for &(sum, count, last_bin) in self.blocks.iter().rev() {
            let exceed = sum / (count as f64);
            while next < TARGETS.len() && exceed > TARGETS[next] * EXCEEDED_TOLERANCE {
                out[next] = self.level_of_bin(last_bin);
                next += 1;
            }
            if next == TARGETS.len() {
                break;
            }
        }
        out
    }
}

/// Computes pilot-corrected L5, L10, L50 and L90 per period from one ordered
/// [`CorrectedDistribution`] per period.
pub(crate) fn pilot_corrected_percentiles(
    pilot_all: &[Distribution; PERIODS],
    pilot_sample: &[Distribution; PERIODS],
    full_sample: &[Distribution; PERIODS],
) -> Percentiles {
    let mut l5 = [f64::NEG_INFINITY; PERIODS];
    let mut l10 = [f64::NEG_INFINITY; PERIODS];
    let mut l50 = [f64::NEG_INFINITY; PERIODS];
    let mut l90 = [f64::NEG_INFINITY; PERIODS];
    for period in 0..PERIODS {
        let dist = CorrectedDistribution::of(
            &pilot_all[period],
            &pilot_sample[period],
            &full_sample[period],
        );
        [l5[period], l10[period], l50[period], l90[period]] = dist.quartiles();
    }
    Percentiles { l5, l10, l50, l90 }
}

#[cfg(test)]
#[path = "percentiles_tests.rs"]
mod tests;
