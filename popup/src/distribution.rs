//! How levels add over time: a distribution of the summed level on a grid of a half or a whole
//! decibel that keeps each bin's mean intensity, and a line's intensities at fixed probabilities (Kurze's quantiles,
//! `physics::percentile`), so independent sounds are added exactly in energy and nearly in level.

use physics::bands::energy;
use physics::percentile::AtProbabilities;

/// The grid of the level distributions: levels at multiples of a step (the resolution's,
/// `crate::percentiles::Resolution`) from [`LEVEL_MIN_DB`] over [`SPAN_DB`], each bin holding the
/// levels rounding to it at their mean intensity; a level below the grid is held in its lowest bin.
pub const LEVEL_MIN_DB: f64 = -30.0;
pub const SPAN_DB: f64 = 180.0;
/// The probabilities at which a line's distribution is read, each with the share of the time it
/// stands for: every percent to 0.99 (the levels exceeded 5 to 90 % of the time within one), then
/// evenly in log(1 - p) to 1 - 1e-8, where a sparse line's rare passes lie (a car a day 10 m away
/// is loud for a few seconds of it).
pub fn node_probabilities() -> Vec<(f64, f64)> {
    const EVEN: usize = 99;
    const TAIL_STEPS: usize = 24;
    let mut nodes: Vec<(f64, f64)> = (0..EVEN)
        .map(|k| ((k as f64 + 0.5) / 100.0, 0.01))
        .collect();
    // -log10(1 - p) from 2 to 8 in steps of a quarter, and the last 1e-8 in one.
    let at = |t: f64| 1.0 - 10f64.powf(-t);
    for k in 0..TAIL_STEPS {
        let (a, b) = (2.0 + k as f64 * 0.25, 2.25 + k as f64 * 0.25);
        nodes.push((at((a + b) / 2.0), at(b) - at(a)));
    }
    nodes.push((1.0 - 0.5e-8, 1e-8));
    nodes
}

/// The nodes ([`node_probabilities`]) with the intensities' parts read once at their probabilities.
fn nodes() -> &'static (AtProbabilities, Vec<f64>) {
    static NODES: std::sync::OnceLock<(AtProbabilities, Vec<f64>)> = std::sync::OnceLock::new();
    NODES.get_or_init(|| {
        let (probabilities, shares): (Vec<f64>, Vec<f64>) =
            node_probabilities().into_iter().unzip();
        (AtProbabilities::new(&probabilities), shares)
    })
}

/// Relative tolerance on the exceedance threshold when reading percentiles from a binned
/// distribution (shared between [`Distribution::exceeded_db`] and building percentiles).
pub(crate) const EXCEEDED_TOLERANCE: f64 = 1.0 - 1e-12;

/// How the summed level is spread over a period: the share of the time in each bin of the level
/// grid with the mean intensity of its moments (so adding sounds loses no energy to the grid), and
/// the share in silence.
#[derive(Clone, Debug)]
pub struct Distribution {
    pub silent: f64,
    /// The grid's step (dB).
    bin_db: f64,
    /// Per bin its share of the time and that share times its moments' mean intensity.
    bins: Vec<[f64; 2]>,
    /// Inclusive start and exclusive end of populated bins (`lo >= hi` when empty).
    lo: usize,
    hi: usize,
}

impl PartialEq for Distribution {
    fn eq(&self, other: &Self) -> bool {
        self.silent == other.silent && self.bin_db == other.bin_db && self.bins == other.bins
    }
}

impl Distribution {
    pub(crate) fn empty(bin_db: f64) -> Self {
        let count = (SPAN_DB / bin_db).round() as usize;
        Distribution {
            silent: 0.0,
            bin_db,
            bins: vec![[0.0; 2]; count],
            lo: count,
            hi: 0,
        }
    }

    /// A distribution holding one steady `intensity` (0: silence) all the time, matching
    /// `silent.over(intensity)` bit-for-bit without allocating a temporary line or distribution.
    pub(crate) fn steady(bin_db: f64, intensity: f64) -> Self {
        let mut dist = Distribution::empty(bin_db);
        if intensity > 0.0 {
            let bin = dist.bin_of_db(10.0 * intensity.log10());
            dist.bins[bin] = [1.0, intensity];
            dist.lo = bin;
            dist.hi = bin + 1;
        } else {
            dist.silent = 1.0;
        }
        dist
    }

    #[inline]
    fn touch(&mut self, bin: usize) {
        if bin < self.lo {
            self.lo = bin;
        }
        if bin + 1 > self.hi {
            self.hi = bin + 1;
        }
    }

    #[inline]
    fn active_slice(&self) -> (usize, &[[f64; 2]]) {
        if self.lo < self.hi {
            (self.lo, &self.bins[self.lo..self.hi])
        } else {
            (0, &[])
        }
    }

    /// The grid's step (dB).
    pub(crate) fn bin_db(&self) -> f64 {
        self.bin_db
    }

    /// The grid's bins: `[share, share * mean_intensity]` per bin.
    pub(crate) fn raw_bins(&self) -> &[[f64; 2]] {
        &self.bins
    }

    /// The grid's bins.
    pub(crate) fn bin_count(&self) -> usize {
        self.bins.len()
    }

    /// The bin of a level; a level under the grid is held in its lowest bin, at its own intensity.
    pub(crate) fn bin_of_db(&self, level_db: f64) -> usize {
        (((level_db - LEVEL_MIN_DB) / self.bin_db).round() as usize).min(self.bins.len() - 1)
    }

    /// Each bin holding a share of the time: its moments' mean intensity and its share.
    pub(crate) fn intensities(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.active_slice()
            .1
            .iter()
            .filter(|[share, _]| *share > 0.0)
            .map(|&[share, weighted]| (weighted / share, share))
    }

    /// Each bin holding a share of the time: its index, its moments' mean intensity and its share.
    pub(crate) fn bins(&self) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        let (offset, slice) = self.active_slice();
        slice
            .iter()
            .enumerate()
            .filter(|(_, [share, _])| *share > 0.0)
            .map(move |(i, &[share, weighted])| (offset + i, weighted / share, share))
    }

    /// The bins a moment at `intensity` (0 silent) moves to with each of `line`'s values times
    /// `scale` (above 0) added (`None`: silence), each visited once, in increasing order, with the
    /// shares of the values that take it there and their shares times their intensities: a
    /// logarithm a moment and a short search a bin, not a bin's arithmetic a value.
    pub(crate) fn runs(
        &self,
        intensity: f64,
        line: (&LineValues, f64),
        visit: &mut impl FnMut(Option<usize>, [f64; 2]),
    ) {
        runs_on(self.bin_db, self.bins.len(), intensity, line, visit);
    }

    /// A distribution of one steady `floor` (0: silence) with one independent `line` added,
    /// matching `Distribution::steady(bin_db, floor).with_line(line)` without allocating or
    /// scanning the intermediate steady grid.
    pub(crate) fn from_steady_and_line(bin_db: f64, floor: f64, line: (&LineValues, f64)) -> Self {
        let mut sum = Distribution::empty(bin_db);
        let intensity = floor.max(0.0);
        runs_on(bin_db, sum.bins.len(), intensity, line, &mut |bin,
                                                               [
            shares,
            weighted,
        ]| match bin {
            Some(bin) => {
                sum.bins[bin][0] += shares;
                sum.bins[bin][1] += intensity * shares + weighted;
                sum.touch(bin);
            }
            None => sum.silent += shares,
        });
        sum
    }

    /// Each level (dB) holding a share of the time, with its share; silence apart.
    pub fn levels(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.intensities()
            .map(|(intensity, share)| (10.0 * intensity.log10(), share))
    }

    /// The level exceeded `exceeded` of the time (dB, `-inf` where silence is).
    pub fn exceeded_db(&self, exceeded: f64) -> f64 {
        let mut above = 0.0;
        let threshold = exceeded * EXCEEDED_TOLERANCE;
        for &[share, weighted] in self.active_slice().1.iter().rev() {
            above += share;
            if share > 0.0 && above > threshold {
                return 10.0 * (weighted / share).log10();
            }
        }
        f64::NEG_INFINITY
    }

    /// A distribution of given levels (dB, `-inf` silent) with their shares of the time.
    #[cfg(test)]
    pub fn of_levels(levels: &[(f64, f64)]) -> Self {
        let mut silence = Distribution::empty(crate::percentiles::Resolution::CLICK.bin_db);
        silence.silent = 1.0;
        let values: Vec<(f64, f64)> = levels
            .iter()
            .map(|&(level, share)| (10f64.powf(level / 10.0), share))
            .collect();
        silence.with_line((&LineValues::of(values), 1.0))
    }

    /// The distribution with an independent line (its values times a scale above 0) added at
    /// every moment: each sum in the bin of its level ([`Self::runs`]), its intensity kept exact.
    pub(crate) fn with_line(&self, line: (&LineValues, f64)) -> Self {
        let mut sum = Distribution::empty(self.bin_db);
        let mut add = |intensity: f64, share: f64| {
            self.runs(intensity, line, &mut |bin, [shares, weighted]| match bin {
                Some(bin) => {
                    sum.bins[bin][0] += share * shares;
                    sum.bins[bin][1] += share * (intensity * shares + weighted);
                    sum.touch(bin);
                }
                None => sum.silent += share * shares,
            });
        };
        if self.silent > 0.0 {
            add(0.0, self.silent);
        }
        for (intensity, share) in self.intensities() {
            add(intensity, share);
        }
        sum
    }

    /// The distribution with an independent `other` added at every moment: its levels as a line's
    /// values, its silence a value of nothing.
    pub(crate) fn with_distribution(&self, other: &Distribution) -> Self {
        let values = [(0.0, other.silent)]
            .into_iter()
            .chain(other.intensities())
            .filter(|&(_, share)| share > 0.0)
            .collect();
        self.with_line((&LineValues::of(values), 1.0))
    }

    /// The distribution with a steady `intensity` (0: silence) added at every moment, matching
    /// `Distribution::steady(self.bin_db, intensity).with_distribution(self)` bit-for-bit
    /// (prefix-sum run differences and zero-floor bin merging) without allocating a [`LineValues`]
    /// table.
    pub(crate) fn over(&self, intensity: f64) -> Self {
        let mut sum = Distribution::empty(self.bin_db);
        let floor = intensity.max(0.0);
        let mut prefix_s = 0.0;
        let mut prefix_w = 0.0;
        if self.silent > 0.0 && floor <= 0.0 {
            prefix_s = self.silent;
            sum.silent += self.silent;
        }
        let last = sum.bins.len() - 1;
        let step = energy(self.bin_db);
        let mut current: Option<(usize, f64, f64, f64)> = None;
        let mut push = |value: f64, share: f64| {
            let next_s = prefix_s + share;
            let next_w = prefix_w + share * value;
            match current {
                None => {
                    let b = sum.bin_of_db(10.0 * (floor + value).log10());
                    let c = energy(LEVEL_MIN_DB + (b as f64 + 0.5) * self.bin_db);
                    current = Some((b, c, prefix_s, prefix_w));
                }
                Some((bin, ceiling, start_s, start_w)) => {
                    if bin != last && value >= ceiling - floor {
                        let run_s = prefix_s - start_s;
                        let run_w = prefix_w - start_w;
                        sum.bins[bin][0] += run_s;
                        sum.bins[bin][1] += floor * run_s + run_w;
                        sum.touch(bin);
                        let mut next_bin = bin;
                        let mut next_ceiling = ceiling;
                        loop {
                            next_bin += 1;
                            next_ceiling *= step;
                            if next_bin == last || floor + value < next_ceiling {
                                break;
                            }
                        }
                        current = Some((next_bin, next_ceiling, prefix_s, prefix_w));
                    }
                }
            }
            prefix_s = next_s;
            prefix_w = next_w;
        };
        if self.silent > 0.0 && floor > 0.0 {
            push(0.0, self.silent);
        }
        for &[share, weighted] in self.active_slice().1 {
            if share > 0.0 {
                push(weighted / share, share);
            }
        }
        if let Some((bin, _, start_s, start_w)) = current {
            let run_s = prefix_s - start_s;
            let run_w = prefix_w - start_w;
            sum.bins[bin][0] += run_s;
            sum.bins[bin][1] += floor * run_s + run_w;
            sum.touch(bin);
        }
        sum
    }

    /// Adds `other`'s shares times `weight`.
    pub(crate) fn add_scaled(&mut self, other: &Distribution, weight: f64) {
        self.silent += other.silent * weight;
        if other.lo >= other.hi || weight == 0.0 {
            return;
        }
        if other.lo < self.lo {
            self.lo = other.lo;
        }
        if other.hi > self.hi {
            self.hi = other.hi;
        }
        for (into, from) in self.bins[other.lo..other.hi]
            .iter_mut()
            .zip(&other.bins[other.lo..other.hi])
        {
            into[0] += from[0] * weight;
            into[1] += from[1] * weight;
        }
    }
}

/// Core bin-run walker for [`Distribution::runs`] and [`Distribution::from_steady_and_line`].
fn runs_on(
    bin_db: f64,
    n_bins: usize,
    intensity: f64,
    (line, scale): (&LineValues, f64),
    visit: &mut impl FnMut(Option<usize>, [f64; 2]),
) {
    let (pairs, sums) = (&line.pairs, &line.sums);
    let run = |from: usize, to: usize| {
        [
            sums[to][0] - sums[from][0],
            scale * (sums[to][1] - sums[from][1]),
        ]
    };
    let mut from = 0;
    if intensity <= 0.0 {
        from = pairs.partition_point(|&(value, _)| value <= 0.0);
        if from > 0 {
            visit(None, run(0, from));
        }
    }
    if from == pairs.len() {
        return;
    }
    // A sum's bin is that of its level: the first value's by its logarithm, then a run ends at
    // the first value whose sum reaches the next bin's lowest intensity, a step of the grid up
    // at a time (each run takes at least one value, each next one a higher bin).
    let last = n_bins - 1;
    let step = energy(bin_db);
    let mut bin = (((10.0 * (intensity + scale * pairs[from].0).log10() - LEVEL_MIN_DB) / bin_db)
        .round() as usize)
        .min(last);
    let mut ceiling = energy(LEVEL_MIN_DB + (bin as f64 + 0.5) * bin_db);
    loop {
        let to = if bin == last {
            pairs.len()
        } else {
            first_at_or_above(pairs, from + 1, (ceiling - intensity) / scale)
        };
        visit(Some(bin), run(from, to));
        from = to;
        let Some(&(value, _)) = pairs.get(from) else {
            break;
        };
        loop {
            bin += 1;
            ceiling *= step;
            if bin == last || intensity + scale * value < ceiling {
                break;
            }
        }
    }
}

/// The first of `pairs` from `from` whose value reaches `limit` (`pairs.len()` if none): probing one,
/// two, four... ahead, then halving, as a run is mostly a few values.
fn first_at_or_above(pairs: &[(f64, f64)], from: usize, limit: f64) -> usize {
    let (mut low, mut step) = (from, 1);
    while low + step - 1 < pairs.len() && pairs[low + step - 1].0 < limit {
        low += step;
        step *= 2;
    }
    let high = (low + step - 1).min(pairs.len());
    low + pairs[low..high].partition_point(|&(value, _)| value < limit)
}

/// A line's intensities with their shares of the time, in increasing order, and the running sums
/// of the shares and of the shares times the intensities ([`Distribution::runs`]).
pub(crate) struct LineValues {
    pairs: Vec<(f64, f64)>,
    /// `sums[k]`: of the first `k` pairs, their shares and their shares times their intensities.
    sums: Vec<[f64; 2]>,
}

impl LineValues {
    /// Of intensities with their shares of the time, in any order.
    pub(crate) fn of(mut pairs: Vec<(f64, f64)>) -> Self {
        if !pairs.windows(2).all(|w| w[0].0 <= w[1].0) {
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let mut sums = Vec::with_capacity(pairs.len() + 1);
        sums.push([0.0; 2]);
        for &(value, share) in &pairs {
            let [shares, weighted] = sums[sums.len() - 1];
            sums.push([shares + share, weighted + share * value]);
        }
        LineValues { pairs, sums }
    }

    /// Each intensity with its share of the time.
    pub(crate) fn pairs(&self) -> &[(f64, f64)] {
        &self.pairs
    }
}

/// Streams Kurze's relative levels (`10 * log10(relative_intensity)`, dB) and their time shares at
/// `lambda` without allocating or sorting a [`LineValues`] table.
pub(crate) fn visit_kurze_levels_db(lambda: f64, mut visit: impl FnMut(f64, f64)) {
    let (at, shares) = nodes();
    for (level_db, &share) in at.relative_levels_db(lambda).zip(shares) {
        visit(level_db, share);
    }
}

/// Streams Kurze's relative intensities and their time shares at `lambda` without allocating or
/// sorting a [`LineValues`] table.
pub(crate) fn visit_kurze_values(lambda: f64, mut visit: impl FnMut(f64, f64)) {
    let (at, shares) = nodes();
    for (relative, &share) in at.relative_intensities(lambda).zip(shares) {
        visit(relative, share);
    }
}

/// A line's intensities relative to its mean, each with its share of the time: Kurze's quantiles
/// at `lambda` (at the nodes), or an event's mean over its duty while it sounds and silence
/// otherwise.
pub(crate) fn line_values(lambda: f64, duty: Option<f64>) -> LineValues {
    LineValues::of(match duty {
        Some(duty) => vec![(0.0, 1.0 - duty), (1.0 / duty, duty)],
        None => {
            let (at, shares) = nodes();
            (at.relative_intensities(lambda))
                .zip(shares.iter().copied())
                .collect()
        }
    })
}

/// The intensities, relative to their mean, of a stream of passes of one level of which `mean`
/// are in progress on average: at a moment their number is Poisson, each at the stream's mean over
/// `mean`; the numbers up to the one a moment in 1e12 exceeds, which takes what is left of the
/// time and of the mean. The time left after the silence is 1 - exp(-mean) read as
/// `-exp_m1(-mean)`: as a difference it is zero under a mean of 1e-16, and the stream's one pass
/// then took none of the time at an infinite intensity.
pub(crate) fn pass_values(mean: f64) -> LineValues {
    let mut share = (-mean).exp();
    let mut pairs = vec![(0.0, share)];
    let (mut time_left, mut mean_left) = (-(-mean).exp_m1(), 1.0);
    let mut count = 0.0;
    loop {
        count += 1.0;
        share *= mean / count;
        if time_left - share <= 1e-12 {
            pairs.push((mean_left / time_left, time_left));
            return LineValues::of(pairs);
        }
        time_left -= share;
        mean_left -= share * count / mean;
        pairs.push((count / mean, share));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream's passes in progress are Poisson: their shares fill the time and keep the mean,
    /// a sparse stream sounding its share of the time at its mean over it, a dense one near its
    /// mean; so does a stream too sparse for 1 - exp(-mean) to hold its share of the time.
    #[test]
    fn passes_in_progress_fill_the_time_and_keep_the_mean() {
        for mean in [f64::MIN_POSITIVE, 1e-18, 1e-4, 0.03, 0.7, 5.0, 60.0] {
            let values = pass_values(mean);
            assert!(
                (values.pairs().iter()).all(|(value, share)| value.is_finite() && *share >= 0.0),
                "{mean}"
            );
            let (shares, energy) = values
                .pairs()
                .iter()
                .fold((0.0, 0.0), |(shares, energy), &(value, share)| {
                    (shares + share, energy + share * value)
                });
            assert!(
                (shares - 1.0).abs() < 1e-9 && (energy - 1.0).abs() < 1e-9,
                "{mean}"
            );
        }
        let sparse = pass_values(0.01);
        assert!((sparse.pairs()[0].1 - 0.990_05).abs() < 1e-5);
        assert_eq!(sparse.pairs()[1].0, 100.0);
        let dense = pass_values(60.0);
        let within: f64 = (dense.pairs().iter())
            .filter(|(value, _)| (0.75..=1.25).contains(value))
            .map(|(_, share)| share)
            .sum();
        assert!(within > 0.94, "{within}");
    }

    /// Adding many lines loses no energy to the grid: 500 identical lines, each soon a small part
    /// of a step of their sum, keep their summed mean (rounding to the grid lost 1.2 dB).
    #[test]
    fn many_quiet_lines_keep_their_energy() {
        let mut sum = Distribution::empty(crate::percentiles::Resolution::CLICK.bin_db);
        sum.silent = 1.0;
        let values = line_values(0.5, None);
        let mean: f64 = values
            .pairs()
            .iter()
            .map(|(value, weight)| value * weight)
            .sum();
        for _ in 0..500 {
            sum = sum.with_line((&values, 1.0));
        }
        let total: f64 = sum
            .intensities()
            .map(|(intensity, share)| intensity * share)
            .sum();
        assert!((total / (500.0 * mean) - 1.0).abs() < 1e-9, "{total}");
    }

    /// The runs put every sum in the bin of its level, as adding the values one by one does: sparse,
    /// dense and steady lines, an event, a silent line, over silence and moments under, within and
    /// above the grid, at both grids.
    #[test]
    fn runs_put_each_sum_in_the_bin_of_its_level() {
        let lines = [
            (line_values(1e-3, None), 1e3),
            (line_values(0.5, None), 1e5),
            (line_values(30.0, None), 2e4),
            (line_values(0.0, Some(0.02)), 1e6),
            (LineValues::of(vec![(0.0, 0.3), (0.0, 0.7)]), 1.0),
            (LineValues::of(vec![(4e4, 1.0)]), 1.0),
        ];
        for bin_db in [0.5, 1.0] {
            let grid = Distribution::empty(bin_db);
            for (line, scale) in &lines {
                for intensity in [0.0, 1e-7, 3.3e3, 1e5, 2.2e7, 1e19] {
                    let mut ours = vec![None; grid.bin_count() + 1];
                    grid.runs(intensity, (line, *scale), &mut |bin, sums| {
                        let at = bin.map_or(grid.bin_count(), |bin| bin);
                        assert!(ours[at].is_none(), "a bin visited twice");
                        ours[at] = Some(sums);
                    });
                    let mut expected = vec![[0.0; 2]; grid.bin_count() + 1];
                    for &(relative, share) in line.pairs() {
                        let value = scale * relative;
                        let sum = intensity + value;
                        let at = if sum > 0.0 {
                            grid.bin_of_db(10.0 * sum.log10())
                        } else {
                            grid.bin_count()
                        };
                        expected[at][0] += share;
                        expected[at][1] += share * value;
                    }
                    for (at, expected) in expected.iter().enumerate() {
                        let [shares, weighted] = ours[at].unwrap_or([0.0; 2]);
                        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs().max(1e-300);
                        assert!(
                            close(shares, expected[0]) && close(weighted, expected[1]),
                            "{bin_db} {intensity} bin {at}: {shares} {weighted} {expected:?}"
                        );
                    }
                }
            }
        }
    }

    /// `Distribution::over` must match `Distribution::steady(bin_db, floor).with_distribution`
    /// bit-for-bit across zero and positive floors, including silent mass and boundary runs.
    #[test]
    fn over_matches_steady_with_distribution_bit_for_bit() {
        let cases = [
            Distribution::from_steady_and_line(
                0.5,
                1000.0,
                (&line_values(0.0, Some(0.55)), 32.589_548_847_509_2),
            ),
            Distribution::from_steady_and_line(
                0.5,
                0.0,
                (&line_values(0.0, Some(0.10)), 1_783.649_089_489_799_5),
            ),
            Distribution::from_steady_and_line(0.5, 0.0, (&line_values(0.4, None), 1e5)),
            Distribution::from_steady_and_line(0.5, 1e-7, (&pass_values(0.03), 1e6)),
            Distribution::steady(0.5, 0.0),
            Distribution::steady(0.5, 1e4),
        ];
        for dist in &cases {
            for floor in [0.0, 1e-7, 1000.0, 1e6] {
                let fast = dist.over(floor);
                let canon = Distribution::steady(dist.bin_db(), floor).with_distribution(dist);
                assert_eq!(
                    fast.silent.to_bits(),
                    canon.silent.to_bits(),
                    "silent mismatch at floor={floor}"
                );
                for (bin, (&f, &c)) in fast.raw_bins().iter().zip(canon.raw_bins()).enumerate() {
                    assert_eq!(
                        (f[0].to_bits(), f[1].to_bits()),
                        (c[0].to_bits(), c[1].to_bits()),
                        "bin {bin} mismatch at floor={floor}: fast={f:?} canon={c:?}"
                    );
                }
            }
        }
    }
}
