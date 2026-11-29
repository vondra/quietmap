//! Unit tests for pilot-corrected ordered building percentiles (`CorrectedDistribution`).

use super::*;
use crate::distribution::Distribution;
use crate::percentiles::{Line, Percentiles, Resolution, Weather, layered_distributions};
use crate::place::pilot::PILOT_RESOLUTION;
use physics::bands::{PERIODS, energy};

fn steady(level_db: f64) -> Distribution {
    Distribution::steady(PILOT_RESOLUTION.bin_db, energy(level_db))
}

fn silent() -> Distribution {
    Distribution::steady(PILOT_RESOLUTION.bin_db, 0.0)
}

fn empty_periods() -> [Distribution; PERIODS] {
    std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db))
}

#[test]
fn pilot_corrected_percentiles_reproduce_steady_below_grid_and_cancel_skew() {
    // Steady 50.0 dB and below-grid steady -50.0 dB must reproduce themselves identically across
    // all four percentiles (L5, L10, L50, L90), matching `Percentiles::of(full_sample)`.
    for level in [50.0, -50.0] {
        let pilot = std::array::from_fn(|_| steady(level));
        let full = std::array::from_fn(|_| steady(level));
        let expected = Percentiles::of(&full);
        let got = pilot_corrected_percentiles(&pilot, &pilot, &full);
        for p in 0..PERIODS {
            assert!(
                (got.l5[p] - level).abs() < 1e-12
                    && (got.l10[p] - level).abs() < 1e-12
                    && (got.l50[p] - level).abs() < 1e-12
                    && (got.l90[p] - level).abs() < 1e-12,
                "steady {level} dB must reproduce itself: got {:?}",
                (got.l5[p], got.l10[p], got.l50[p], got.l90[p])
            );
            assert!((got.l50[p] - expected.l50[p]).abs() < 1e-12);
        }
    }

    // Cancelling pilot correction on a multi-level distribution must reproduce `Percentiles::of`.
    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    for wall in 0..10usize {
        let true_db = 40.0 + 2.0 * wall as f64;
        let pilot_d = steady(true_db + 2.0);
        let full_d = steady(true_db);
        for period in 0..PERIODS {
            pilot_all[period].add_scaled(&pilot_d, 0.1);
            if wall >= 5 {
                pilot_sample[period].add_scaled(&pilot_d, 0.2);
                full_sample[period].add_scaled(&full_d, 0.2);
            }
        }
    }
    let exact_when_equal = pilot_corrected_percentiles(&pilot_sample, &pilot_sample, &full_sample);
    let raw_sampled = Percentiles::of(&full_sample);
    for p in 0..PERIODS {
        assert!((exact_when_equal.l5[p] - raw_sampled.l5[p]).abs() < 1e-12);
        assert!((exact_when_equal.l10[p] - raw_sampled.l10[p]).abs() < 1e-12);
        assert!((exact_when_equal.l50[p] - raw_sampled.l50[p]).abs() < 1e-12);
        assert!((exact_when_equal.l90[p] - raw_sampled.l90[p]).abs() < 1e-12);
    }

    let corrected = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    assert!(raw_sampled.l50[0] >= 53.5);
    assert!(
        (corrected.l50[0] - 49.0).abs() <= 1.2,
        "expected pilot-corrected L50 ~49 dB, got {}",
        corrected.l50[0]
    );

    // Bimodal front/courtyard cliff (42 dB vs 62 dB): oversampling the loud street cancels cleanly.
    let mut bi_all = empty_periods();
    let mut bi_sample = empty_periods();
    let mut bi_full = empty_periods();
    let quiet = steady(42.0);
    let loud = steady(62.0);
    for period in 0..PERIODS {
        bi_all[period].add_scaled(&quiet, 0.55);
        bi_all[period].add_scaled(&loud, 0.45);
        bi_sample[period].add_scaled(&quiet, 0.375);
        bi_sample[period].add_scaled(&loud, 0.625);
        bi_full[period].add_scaled(&quiet, 0.375);
        bi_full[period].add_scaled(&loud, 0.625);
    }
    let bi_corrected = pilot_corrected_percentiles(&bi_all, &bi_sample, &bi_full);
    assert!((bi_corrected.l50[0] - 42.0).abs() <= 1e-9);
    assert!((bi_corrected.l10[0] - 62.0).abs() <= 1e-9);
}

#[test]
fn pilot_corrected_percentiles_keep_paired_bin_intensity_and_below_grid_mass() {
    // 1. Two distinct steady levels below -30 dB (10 % at -31 dB, 90 % at -60 dB) with 62.5 % loud
    //    sample skew: paired intensity recovers the true -41.0 dB bin-0 mean.
    let mut sub_all = empty_periods();
    let mut sub_sample = empty_periods();
    let mut sub_full = empty_periods();
    let hi = steady(-31.0);
    let lo = steady(-60.0);
    for period in 0..PERIODS {
        sub_all[period].add_scaled(&hi, 0.10);
        sub_all[period].add_scaled(&lo, 0.90);
        sub_sample[period].add_scaled(&hi, 0.625);
        sub_sample[period].add_scaled(&lo, 0.375);
        sub_full[period].add_scaled(&hi, 0.625);
        sub_full[period].add_scaled(&lo, 0.375);
    }
    let expected_sub_db = 10.0 * (0.10 * energy(-31.0) + 0.90 * energy(-60.0)).log10();
    let got_sub = pilot_corrected_percentiles(&sub_all, &sub_sample, &sub_full);
    for p in 0..PERIODS {
        for v in [
            got_sub.l5[p],
            got_sub.l10[p],
            got_sub.l50[p],
            got_sub.l90[p],
        ] {
            assert!(
                (v - expected_sub_db).abs() < 1e-9,
                "paired bin-0 intensity must recover {expected_sub_db:.3} dB, got {v:.3} dB"
            );
        }
    }

    // 2. Two distinct steady levels within 0.8 dB (20 % at 50.0 dB, 80 % at 50.8 dB, 62.5 % sample
    //    at 50.0 dB): matches exact census reader (L90 = 50.0, L50 = L10 = L5 = 50.8).
    let mut inbin_all = empty_periods();
    let mut inbin_sample = empty_periods();
    let mut inbin_full = empty_periods();
    let mut inbin_census = empty_periods();
    let a = steady(50.0);
    let b = steady(50.8);
    for period in 0..PERIODS {
        inbin_all[period].add_scaled(&a, 0.20);
        inbin_all[period].add_scaled(&b, 0.80);
        inbin_sample[period].add_scaled(&a, 0.625);
        inbin_sample[period].add_scaled(&b, 0.375);
        inbin_full[period].add_scaled(&a, 0.625);
        inbin_full[period].add_scaled(&b, 0.375);
        inbin_census[period].add_scaled(&a, 0.20);
        inbin_census[period].add_scaled(&b, 0.80);
    }
    let expected = Percentiles::of(&inbin_census);
    let got = pilot_corrected_percentiles(&inbin_all, &inbin_sample, &inbin_full);
    assert!(
        (got.l5[0] - expected.l5[0]).abs() < 1e-9
            && (got.l10[0] - expected.l10[0]).abs() < 1e-9
            && (got.l50[0] - expected.l50[0]).abs() < 1e-9
            && (got.l90[0] - expected.l90[0]).abs() < 1e-9
    );

    // 3. Eight silent picked walls out of 100 while the other 92 are steady at -50 dB: retains all
    //    0.92 finite mass (> 0.90), keeping L90 at -50.0 dB rather than -inf.
    let quiet = steady(-50.0);
    let mut q_all = empty_periods();
    let mut q_sample = empty_periods();
    let mut q_full = empty_periods();
    for period in 0..PERIODS {
        q_all[period].add_scaled(&silent(), 0.08);
        q_all[period].add_scaled(&quiet, 0.92);
        q_sample[period].add_scaled(&silent(), 1.0);
        q_full[period].add_scaled(&silent(), 1.0);
    }
    let got_q = pilot_corrected_percentiles(&q_all, &q_sample, &q_full);
    for p in 0..PERIODS {
        for v in [got_q.l5[p], got_q.l10[p], got_q.l50[p], got_q.l90[p]] {
            assert!((v - (-50.0)).abs() < 1e-9, "expected -50.0 dB, got {v}");
        }
    }
}

#[test]
fn pilot_corrected_percentiles_never_invert_on_matching_coarse_shares_or_random_inputs() {
    let mut matched_all = empty_periods();
    let mut matched_sample = empty_periods();
    let mut matched_full = empty_periods();
    for p in 0..PERIODS {
        matched_all[p].add_scaled(&steady(49.1), 0.04);
        matched_all[p].add_scaled(&steady(52.9), 0.04);
        matched_all[p].add_scaled(&steady(50.9), 0.46);
        matched_all[p].add_scaled(&steady(51.1), 0.46);
        matched_sample[p].add_scaled(&steady(49.1), 0.50);
        matched_sample[p].add_scaled(&steady(52.9), 0.50);
        matched_full[p].add_scaled(&steady(50.5), 0.50);
        matched_full[p].add_scaled(&steady(52.9), 0.50);
    }
    let got = pilot_corrected_percentiles(&matched_all, &matched_sample, &matched_full);
    for p in 0..PERIODS {
        assert!(got.l5[p] >= got.l10[p] && got.l10[p] >= got.l50[p] && got.l50[p] >= got.l90[p]);
        assert!(
            got.l90[p] >= 50.0 && got.l50[p] >= 50.5 && got.l50[p] <= 52.0 && got.l5[p] <= 53.0
        );
    }

    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next_unit = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
    };
    let build_dist = |atoms: &[(Option<f64>, f64)]| -> Distribution {
        let mut d = Distribution::empty(Resolution::CLICK.bin_db);
        for &(level, share) in atoms {
            match level {
                Some(db) => d.add_scaled(&steady(db), share),
                None => d.silent += share,
            }
        }
        d
    };
    for case in 0..250usize {
        let mut pilot_all = empty_periods();
        let mut pilot_sample = empty_periods();
        let mut full_sample = empty_periods();
        for p in 0..PERIODS {
            let n_atoms = 1 + (case % 5);
            let mut shares_a: Vec<f64> = (0..n_atoms).map(|_| 0.05 + next_unit()).collect();
            let sum_a: f64 = shares_a.iter().sum();
            for s in &mut shares_a {
                *s /= sum_a;
            }
            let shares_s = if case % 3 == 0 {
                shares_a.clone()
            } else {
                let mut v: Vec<f64> = (0..n_atoms).map(|_| 0.05 + next_unit()).collect();
                let s: f64 = v.iter().sum();
                for x in &mut v {
                    *x /= s;
                }
                v
            };
            let (mut atoms_all, mut atoms_sample, mut atoms_full) = (
                Vec::with_capacity(n_atoms),
                Vec::with_capacity(n_atoms),
                Vec::with_capacity(n_atoms),
            );
            for i in 0..n_atoms {
                let base = if case % 7 == 0 && i == 0 {
                    -55.0 + 25.0 * next_unit()
                } else {
                    40.0 + (i as f64) * 2.0
                };
                if case % 11 == 0 && i == 0 {
                    atoms_all.push((None, shares_a[i]));
                    atoms_sample.push((None, shares_s[i]));
                    atoms_full.push((None, shares_s[i]));
                } else {
                    let l_all = base + 1.8 * next_unit() - 0.9;
                    let l_sample = base + 1.8 * next_unit() - 0.9;
                    let l_full = l_sample + 3.0 * next_unit() - 1.5;
                    atoms_all.push((Some(l_all), shares_a[i]));
                    atoms_sample.push((Some(l_sample), shares_s[i]));
                    atoms_full.push((Some(l_full), shares_s[i]));
                }
            }
            pilot_all[p] = build_dist(&atoms_all);
            pilot_sample[p] = build_dist(&atoms_sample);
            full_sample[p] = build_dist(&atoms_full);
        }
        let res = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
        for p in 0..PERIODS {
            assert!(
                res.l5[p] >= res.l10[p] && res.l10[p] >= res.l50[p] && res.l50[p] >= res.l90[p],
                "case {case} period {p} inverted: {:?}",
                (res.l5[p], res.l10[p], res.l50[p], res.l90[p])
            );
        }
    }
}

/// Half wall length silent on pilot, half steady 40 dB; picks all on sounding walls completed at
/// 50 dB -> L90 is silence (-inf), sounding percentiles stay at 50 dB.
#[test]
fn half_silent_pilot_completed_louder_keeps_silent_l90() {
    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    for p in 0..PERIODS {
        pilot_all[p].add_scaled(&silent(), 0.5);
        pilot_all[p].add_scaled(&steady(40.0), 0.5);
        pilot_sample[p].add_scaled(&steady(40.0), 1.0);
        full_sample[p].add_scaled(&steady(50.0), 1.0);
    }
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    assert_eq!(got.l90[0], f64::NEG_INFINITY);
    assert!((got.l5[0] - 50.0).abs() < 1e-6 && (got.l10[0] - 50.0).abs() < 1e-6);
}

/// 49.9 % steady at 40 dB and 50.1 % at 60 dB, 5 of 8 picks quiet, perfect pilots -> L50 = 60 dB.
#[test]
fn perfect_pilot_skewed_sample_matches_census_l50() {
    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    let mut census = empty_periods();
    for p in 0..PERIODS {
        pilot_all[p].add_scaled(&steady(40.0), 0.499);
        pilot_all[p].add_scaled(&steady(60.0), 0.501);
        pilot_sample[p].add_scaled(&steady(40.0), 0.625);
        pilot_sample[p].add_scaled(&steady(60.0), 0.375);
        full_sample[p].add_scaled(&steady(40.0), 0.625);
        full_sample[p].add_scaled(&steady(60.0), 0.375);
        census[p].add_scaled(&steady(40.0), 0.499);
        census[p].add_scaled(&steady(60.0), 0.501);
    }
    let exp = Percentiles::of(&census);
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    assert!((got.l50[0] - exp.l50[0]).abs() < 1e-6 && (got.l90[0] - exp.l90[0]).abs() < 1e-6);
}

/// Identical 50/50 pilots (40 and 80 dB) with completed sample all at 41.0000000001 dB -> all four
/// Percentiles stay flat at 41.0000000001 dB.
#[test]
fn identical_pilots_with_completed_near_bin_edge_stay_flat() {
    let target = 41.000_000_000_1;
    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    for p in 0..PERIODS {
        pilot_all[p].add_scaled(&steady(40.0), 0.5);
        pilot_all[p].add_scaled(&steady(80.0), 0.5);
        pilot_sample[p].add_scaled(&steady(40.0), 0.5);
        pilot_sample[p].add_scaled(&steady(80.0), 0.5);
        full_sample[p].add_scaled(&steady(target), 1.0);
    }
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    for v in [got.l5[0], got.l10[0], got.l50[0], got.l90[0]] {
        assert!((v - target).abs() < 1e-9, "expected {target}, got {v}");
    }
}

/// 100 equal walls, 8 picked pilots at -60 dB and 92 at -40 dB; all completed walls silent ->
/// Corrected finite share 1 + 0 - 1 = 0 -> four nulls (-inf).
#[test]
fn zero_corrected_finite_share_returns_all_silent() {
    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    for p in 0..PERIODS {
        pilot_all[p].add_scaled(&steady(-60.0), 0.08);
        pilot_all[p].add_scaled(&steady(-40.0), 0.92);
        pilot_sample[p].add_scaled(&steady(-60.0), 1.0);
        full_sample[p].add_scaled(&silent(), 1.0);
    }
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    for v in [got.l5[0], got.l10[0], got.l50[0], got.l90[0]] {
        assert_eq!(v, f64::NEG_INFINITY);
    }
}

/// 49.9 % quiet walls (99 % at 40 dB, 1 % at 42 dB) and 50.1 % loud walls
/// (99 % at 60 dB, 1 % at 62 dB), 5 of 8 picks quiet; every pilot (`PILOT_RESOLUTION`) and
/// Completed wall (`Resolution::CLICK`) has those exact levels and shares -> exact census L50=60.
#[test]
fn perfect_pilots_with_small_neighbour_event_match_census_l50() {
    let two_level = |lo_db: f64, hi_db: f64, bin_db: f64| -> Distribution {
        let mut d = Distribution::empty(bin_db);
        d.add_scaled(&Distribution::steady(bin_db, energy(lo_db)), 0.99);
        d.add_scaled(&Distribution::steady(bin_db, energy(hi_db)), 0.01);
        d
    };
    let quiet_pilot = two_level(40.0, 42.0, PILOT_RESOLUTION.bin_db);
    let loud_pilot = two_level(60.0, 62.0, PILOT_RESOLUTION.bin_db);
    let quiet_full = two_level(40.0, 42.0, Resolution::CLICK.bin_db);
    let loud_full = two_level(60.0, 62.0, Resolution::CLICK.bin_db);
    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    let mut census = empty_periods();
    for p in 0..PERIODS {
        pilot_all[p].add_scaled(&quiet_pilot, 0.499);
        pilot_all[p].add_scaled(&loud_pilot, 0.501);
        pilot_sample[p].add_scaled(&quiet_pilot, 0.625);
        pilot_sample[p].add_scaled(&loud_pilot, 0.375);
        full_sample[p].add_scaled(&quiet_full, 0.625);
        full_sample[p].add_scaled(&loud_full, 0.375);
        census[p].add_scaled(&quiet_full, 0.499);
        census[p].add_scaled(&loud_full, 0.501);
    }
    let exp = Percentiles::of(&census);
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    for (name, g, e) in [
        ("L5", got.l5[0], exp.l5[0]),
        ("L10", got.l10[0], exp.l10[0]),
        ("L50", got.l50[0], exp.l50[0]),
        ("L90", got.l90[0], exp.l90[0]),
    ] {
        assert!((g - e).abs() < 1e-9, "{name}: expected {e:.6}, got {g:.6}");
    }
}

/// A moving Kurze line beside a steady source on both quiet (49.9 %) and loud
/// (50.1 %) walls, 5 of 8 picks quiet, built through `layered_distributions` at `PILOT_RESOLUTION`
/// Vs `Resolution::CLICK`: when completed walls match their pilots, all four percentiles equal the
/// Exact census of the pilots.
#[test]
fn perfect_pilots_moving_line_beside_steady_match_census() {
    let wall_dist = |steady_db: f64, line_db: f64, res: Resolution| -> [Distribution; PERIODS] {
        let line = Line::at_lambda(
            &Weather::default(),
            ([energy(line_db); PERIODS], [0.5; PERIODS]),
        );
        layered_distributions(
            &[
                (&[], [energy(steady_db); PERIODS]),
                (&[line], [0.0; PERIODS]),
            ],
            res,
        )
        .1
    };
    let quiet_pilot = wall_dist(40.0, 44.0, PILOT_RESOLUTION);
    let loud_pilot = wall_dist(60.0, 64.0, PILOT_RESOLUTION);
    let quiet_full = wall_dist(40.0, 44.0, Resolution::CLICK);
    let loud_full = wall_dist(60.0, 64.0, Resolution::CLICK);

    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    let mut census = empty_periods();
    for p in 0..PERIODS {
        pilot_all[p].add_scaled(&quiet_pilot[p], 0.499);
        pilot_all[p].add_scaled(&loud_pilot[p], 0.501);
        pilot_sample[p].add_scaled(&quiet_pilot[p], 0.625);
        pilot_sample[p].add_scaled(&loud_pilot[p], 0.375);
        full_sample[p].add_scaled(&quiet_full[p], 0.625);
        full_sample[p].add_scaled(&loud_full[p], 0.375);
        census[p].add_scaled(&quiet_pilot[p], 0.499);
        census[p].add_scaled(&loud_pilot[p], 0.501);
    }
    let exp = Percentiles::of(&census);
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    for (name, g, e) in [
        ("L5", got.l5[0], exp.l5[0]),
        ("L10", got.l10[0], exp.l10[0]),
        ("L50", got.l50[0], exp.l50[0]),
        ("L90", got.l90[0], exp.l90[0]),
    ] {
        assert!(
            (g - e).abs() < 1e-9,
            "moving line beside steady must match census at {name}: expected {e:.6}, got {g:.6}"
        );
    }
}

/// Paired residuals (`all + (completed - picked)`) must cancel identical pilot and completed terms
/// to the bit at a percentile threshold, both when every bin is unchanged and when only the upper
/// tail is unchanged.
#[test]
fn perfect_pilots_cancel_at_percentile_threshold_in_paired_residual() {
    let loud_w = 0.499_999_999_999_500_07;
    let quiet_w = 1.0 - loud_w;
    let quiet = steady(40.0);
    let loud = steady(60.0);

    // 1. Bit-identical pilot and completed distributions: census gives L50 = 60.0 dB.
    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    let mut census = empty_periods();
    for p in 0..PERIODS {
        pilot_all[p].add_scaled(&quiet, quiet_w);
        pilot_all[p].add_scaled(&loud, loud_w);
        pilot_sample[p].add_scaled(&quiet, 0.375);
        pilot_sample[p].add_scaled(&loud, 0.625);
        full_sample[p].add_scaled(&quiet, 0.375);
        full_sample[p].add_scaled(&loud, 0.625);
        census[p].add_scaled(&quiet, quiet_w);
        census[p].add_scaled(&loud, loud_w);
    }
    let exp = Percentiles::of(&census);
    assert!(
        (exp.l50[0] - 60.0).abs() < 1e-12,
        "census fixture must cross 0.5 at 60 dB, got {}",
        exp.l50[0]
    );
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    assert_eq!(
        got.l50[0].to_bits(),
        exp.l50[0].to_bits(),
        "exact cancellation at L50 threshold must give {} dB, got {} dB",
        exp.l50[0],
        got.l50[0]
    );

    // 2. Quiet walls shift 40 -> 41 dB while loud walls stay identical (0.625 sample, loud_w pop):
    //    upper-tail residual still cancels to 0.0 so L50 stays 60.0 dB.
    let mut shifted_full = empty_periods();
    let shifted_quiet = steady(41.0);
    for dist in &mut shifted_full {
        dist.add_scaled(&shifted_quiet, 0.375);
        dist.add_scaled(&loud, 0.625);
    }
    let got_shifted = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &shifted_full);
    assert!(
        (got_shifted.l50[0] - 60.0).abs() < 1e-12,
        "unchanged upper-tail residual must stay 60.0 dB, got {}",
        got_shifted.l50[0]
    );
}

/// Sixteen identical walls of steady intensity 668.343917568614 across ten equal weather states
/// and eight picks must read the census bin mean (28.249999999999996 -> 28.2 dB) rather than
/// clamping to the nominal bin edge (28.25 -> 28.3 dB).
#[test]
fn identical_walls_at_bin_edge_match_census_without_clamp() {
    let intensity = 668.343_917_568_614;
    let wall_pilot =
        crate::percentiles::distributions_of(&[], [intensity; PERIODS], PILOT_RESOLUTION);
    let wall_full =
        crate::percentiles::distributions_of(&[], [intensity; PERIODS], Resolution::CLICK);
    assert_eq!(wall_pilot, wall_full);

    let mut pilot_all = empty_periods();
    let mut pilot_sample = empty_periods();
    let mut full_sample = empty_periods();
    let mut census = empty_periods();
    for wall in 0..16usize {
        for p in 0..PERIODS {
            pilot_all[p].add_scaled(&wall_pilot[p], 1.0 / 16.0);
            census[p].add_scaled(&wall_full[p], 1.0 / 16.0);
            if wall < 8 {
                pilot_sample[p].add_scaled(&wall_pilot[p], 1.0 / 8.0);
                full_sample[p].add_scaled(&wall_full[p], 1.0 / 8.0);
            }
        }
    }
    let exp = Percentiles::of(&census);
    let round_tenth = |v: f64| (v * 10.0).round() / 10.0;
    assert_eq!(
        round_tenth(exp.l50[0]),
        28.2,
        "census fixture must print 28.2 dB, raw {:.16}",
        exp.l50[0]
    );
    let got = pilot_corrected_percentiles(&pilot_all, &pilot_sample, &full_sample);
    let printed = [
        round_tenth(got.l5[0]),
        round_tenth(got.l10[0]),
        round_tenth(got.l50[0]),
        round_tenth(got.l90[0]),
    ];
    assert_eq!(
        printed,
        [28.2, 28.2, 28.2, 28.2],
        "unchanged distribution must match census 28.2 dB without edge clamp, got {printed:?} (raw {:?} vs census {:?})",
        [got.l5[0], got.l10[0], got.l50[0], got.l90[0]],
        [exp.l5[0], exp.l10[0], exp.l50[0], exp.l90[0]]
    );
    assert_eq!(got.l5[0].to_bits(), exp.l5[0].to_bits());
    assert_eq!(got.l10[0].to_bits(), exp.l10[0].to_bits());
    assert_eq!(got.l50[0].to_bits(), exp.l50[0].to_bits());
    assert_eq!(got.l90[0].to_bits(), exp.l90[0].to_bits());
}
