//! Tests of how a level spreads over time: passes, many quiet lines, runs, and the steady fast path.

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
