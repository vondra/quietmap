//! Unit tests for nested length-systematic stratification, variance, single-pass energy clamping,
//! grouped refinement (aircraft and 6th challenger), and pilot-corrected building percentiles.

use super::*;
use crate::place::stratify_plan::{
    WatchedRow, design_variance, needs_refinement, nested_systematic_plan,
};
use crate::rows::Object;

fn test_pilot(total_nden: f64, aircraft_amount: f64, groups: &[(u64, f64)]) -> WallPilot {
    WallPilot {
        total_nden,
        mean_sone: [total_nden; PERIODS],
        distributions: std::array::from_fn(|_| Distribution::empty(Resolution::MAP.bin_db)),
        layer_nden: [0.0; 6],
        group_amount: groups.iter().copied().collect(),
        group_energy: groups
            .iter()
            .map(|&(k, a)| (k, [a * 100.0; PERIODS]))
            .collect(),
        contributors: BTreeMap::new(),
        aircraft_amount,
        rest_amount: 0.0,
    }
}

fn test_wall(
    rx: usize,
    total_nden: f64,
    aircraft_share: f64,
    group_shares: &[(u64, f64)],
    group_energies: &[(u64, [f64; PERIODS])],
) -> WallFinal {
    WallFinal {
        rx,
        loudness: Loudness {
            mean_sone: [total_nden; PERIODS],
            nden_sone: total_nden,
        },
        distributions: std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db)),
        layer_ndens: [None; 6],
        layer_curves: Vec::new(),
        group_shares: group_shares.iter().copied().collect(),
        group_energies: group_energies.iter().copied().collect(),
        contributors: BTreeMap::new(),
        aircraft_share,
        rest_share: 0.0,
    }
}

#[test]
fn complete_stratum_uses_exact_own_wall_weights() {
    let lengths = [3.0, 5.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0];
    let perimeter: f64 = lengths.iter().sum();
    let weights: Vec<f64> = lengths.iter().map(|&l| l / perimeter).collect();
    let plan = nested_systematic_plan(&weights, 42, 1);
    assert!(plan[0].complete);
    let diffs = [0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let correction: f64 = plan
        .iter()
        .flat_map(|s| s.draw_weights(&weights))
        .map(|(rx, w)| w * diffs[rx])
        .sum();
    assert!(
        (correction - 20.0 / perimeter).abs() < 1e-12,
        "expected {}, got {correction}",
        20.0 / perimeter
    );
    assert_eq!(design_variance(&plan, &weights, |rx| diffs[rx]), 0.0);
}

#[test]
fn nested_systematic_plan_is_strict_subset_unbiased_and_nonzero_var_on_single_pick() {
    let raw = [
        1.0, 1.0, 1.0, 14.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
    ];
    let total: f64 = raw.iter().sum();
    let weights: Vec<f64> = raw.iter().map(|&v| v / total).collect();
    for seed in 0..50u64 {
        let r1 = nested_systematic_plan(&weights, seed, 1);
        let r2 = nested_systematic_plan(&weights, seed, 2);
        let s1: BTreeSet<usize> = r1.iter().flat_map(|s| s.picks.iter().copied()).collect();
        let s2: BTreeSet<usize> = r2.iter().flat_map(|s| s.picks.iter().copied()).collect();
        assert!(
            s1.is_subset(&s2),
            "seed {seed}: R1 {s1:?} not subset of R2 {s2:?}"
        );
        for s in r1.iter().chain(&r2) {
            for &rx in &s.picks {
                assert!(s.members.contains(&rx));
            }
        }
    }

    let eq_weights = vec![1.0 / 16.0; 16];
    // Within-quarter ramp (first half 0, second half 4) so systematic picks inside a quarter differ.
    let diffs: Vec<f64> = (0..16)
        .map(|i| if (i % 4) >= 2 { 4.0 } else { 0.0 })
        .collect();
    let mut est_sum = 0.0;
    let mut positive_var = 0usize;
    let trials = 200u64;
    for seed in 1..=trials {
        let r1 = nested_systematic_plan(&eq_weights, seed, 1);
        let corr: f64 = r1
            .iter()
            .flat_map(|s| s.draw_weights(&eq_weights))
            .map(|(rx, w)| w * diffs[rx])
            .sum();
        est_sum += 10.0 + corr;
        if design_variance(&r1, &eq_weights, |rx| diffs[rx]) > 0.0 {
            positive_var += 1;
        }
    }
    let mean_est = est_sum / trials as f64;
    assert!(
        (mean_est - 12.0).abs() < 0.2,
        "expected unbiased mean ~12.0, got {mean_est}"
    );
    assert!(
        positive_var == trials as usize,
        "expected within-stratum variance > 0 on all seeds, got {positive_var}"
    );

    let skewed_plan = vec![
        StratumPlan {
            members: vec![0, 1, 2],
            stratum_weight: 0.5,
            complete: false,
            picks: vec![0, 0],
        },
        StratumPlan {
            members: vec![3, 4],
            stratum_weight: 0.5,
            complete: true,
            picks: vec![3, 4],
        },
    ];
    let skewed_weights = [0.40, 0.05, 0.05, 0.25, 0.25];
    let skewed_diffs = [3.0, 0.0, 0.0, 0.0, 0.0];
    let var = design_variance(&skewed_plan, &skewed_weights, |rx| skewed_diffs[rx]);
    assert!(
        var > 0.0,
        "single-pick incomplete stratum must have > 0 variance"
    );
}

#[test]
fn energy_clamping_runs_once_and_refinement_watches_aircraft_and_sixth_challenger() {
    let w3 = [1.0 / 3.0; 3];
    let mut p0 = test_pilot(10.0, 0.0, &[(1, 1.0)]);
    p0.group_energy.insert(1, [6.0; PERIODS]);
    let mut p1 = test_pilot(10.0, 0.0, &[(1, 1.0)]);
    p1.group_energy.insert(1, [0.0; PERIODS]);
    let mut p2 = test_pilot(10.0, 0.0, &[(1, 1.0)]);
    p2.group_energy.insert(1, [0.0; PERIODS]);
    let clamp_plan = vec![
        StratumPlan {
            members: vec![0, 2],
            stratum_weight: 0.5,
            complete: false,
            picks: vec![0],
        },
        StratumPlan {
            members: vec![1],
            stratum_weight: 0.5,
            complete: true,
            picks: vec![1],
        },
    ];
    let mut completed = BTreeMap::new();
    completed.insert(
        0,
        test_wall(0, 10.0, 0.0, &[(1, 1.0)], &[(1, [0.0; PERIODS])]),
    );
    completed.insert(
        1,
        test_wall(1, 10.0, 0.0, &[(1, 1.0)], &[(1, [2.0; PERIODS])]),
    );
    let reduced = combine_stratified(
        &clamp_plan,
        &w3,
        [true; 6],
        vec![p0, p1, p2],
        Vec::new(),
        completed,
    );
    let energy_after = reduced.energy_override.unwrap()[&1][0];
    assert!(
        energy_after.abs() < 1e-12,
        "clamping once after all strata must yield 0.0, got {energy_after}"
    );

    // Aircraft row variance alone triggers Round 2.
    let w16 = vec![1.0 / 16.0; 16];
    let plan_r1 = nested_systematic_plan(&w16, 7, 1);
    let pilots_ac: Vec<WallPilot> = (0..16)
        .map(|_| test_pilot(10.0, 2.0, &[(1, 8.0)]))
        .collect();
    let mut comp_ac = BTreeMap::new();
    for (idx, rx) in plan_r1
        .iter()
        .flat_map(|s| s.picks.iter().copied())
        .enumerate()
    {
        let ac_share = if idx % 2 == 0 { 0.4 } else { 0.0 };
        comp_ac.insert(
            rx,
            test_wall(rx, 10.0, ac_share, &[(1, 1.0 - ac_share)], &[]),
        );
    }
    let mut row_map = HashMap::new();
    row_map.insert(1, WatchedRow::Ground(Object::Group(1)));
    assert!(
        needs_refinement(&plan_r1, &w16, &pilots_ac, &comp_ac, &row_map),
        "aircraft variance must trigger Round 2 refinement"
    );

    // Six ground rows where rows 1..=5 have ZERO full-minus-pilot variance across all walls and
    // ONLY row 6 (the 6th challenger, trading off against a 7th row) varies inside each quarter.
    let pilot_groups = [
        (1, 2.0),
        (2, 1.8),
        (3, 1.6),
        (4, 1.4),
        (5, 1.2),
        (6, 1.0),
        (7, 1.0),
    ];
    let pilots_sixth: Vec<WallPilot> = (0..16)
        .map(|_| test_pilot(10.0, 0.0, &pilot_groups))
        .collect();
    let mut comp_sixth = BTreeMap::new();
    for (idx, rx) in plan_r1
        .iter()
        .flat_map(|s| s.picks.iter().copied())
        .enumerate()
    {
        // Alternate row 6 and row 7 within each quarter while keeping total Nden and rows 1..=5 exact.
        let (s6, s7) = if idx % 2 == 0 {
            (0.18, 0.02)
        } else {
            (0.02, 0.18)
        };
        comp_sixth.insert(
            rx,
            test_wall(
                rx,
                10.0,
                0.0,
                &[
                    (1, 0.20),
                    (2, 0.18),
                    (3, 0.16),
                    (4, 0.14),
                    (5, 0.12),
                    (6, s6),
                    (7, s7),
                ],
                &[],
            ),
        );
    }
    let row_map_7: HashMap<u64, WatchedRow> = (1..=7)
        .map(|id| (id, WatchedRow::Ground(Object::Group(id))))
        .collect();
    assert!(
        needs_refinement(&plan_r1, &w16, &pilots_sixth, &comp_sixth, &row_map_7),
        "6th challenger row variance alone must trigger Round 2 refinement"
    );
}

#[test]
fn pilot_corrected_percentiles_reproduce_steady_below_grid_and_cancel_skew() {
    let steady_dist = |level_db: f64, bin_db: f64| -> Distribution {
        let mut d = Distribution::empty(bin_db);
        d.silent = 1.0;
        d.over(physics::bands::energy(level_db))
    };

    // Steady 50.0 dB and below-grid steady -50.0 dB must reproduce themselves identically across
    // all four percentiles (L5, L10, L50, L90), matching `Percentiles::of(full_strat)`.
    for level in [50.0, -50.0] {
        let pilot = std::array::from_fn(|_| steady_dist(level, Resolution::MAP.bin_db));
        let full = std::array::from_fn(|_| steady_dist(level, Resolution::CLICK.bin_db));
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
    let mut pilot_all = std::array::from_fn(|_| Distribution::empty(Resolution::MAP.bin_db));
    let mut pilot_strat = std::array::from_fn(|_| Distribution::empty(Resolution::MAP.bin_db));
    let mut full_strat = std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
    for wall in 0..10usize {
        let true_db = 40.0 + 2.0 * wall as f64;
        let pilot_d = steady_dist(true_db + 2.0, Resolution::MAP.bin_db);
        let full_d = steady_dist(true_db, Resolution::CLICK.bin_db);
        for period in 0..PERIODS {
            pilot_all[period].add_scaled(&pilot_d, 0.1);
            if wall >= 5 {
                pilot_strat[period].add_scaled(&pilot_d, 0.2);
                full_strat[period].add_scaled(&full_d, 0.2);
            }
        }
    }
    let exact_when_equal = pilot_corrected_percentiles(&pilot_strat, &pilot_strat, &full_strat);
    let raw_sampled = Percentiles::of(&full_strat);
    for p in 0..PERIODS {
        assert!((exact_when_equal.l5[p] - raw_sampled.l5[p]).abs() < 1e-12);
        assert!((exact_when_equal.l10[p] - raw_sampled.l10[p]).abs() < 1e-12);
        assert!((exact_when_equal.l50[p] - raw_sampled.l50[p]).abs() < 1e-12);
        assert!((exact_when_equal.l90[p] - raw_sampled.l90[p]).abs() < 1e-12);
    }

    let corrected = pilot_corrected_percentiles(&pilot_all, &pilot_strat, &full_strat);
    assert!(raw_sampled.l50[0] >= 53.5);
    assert!(
        (corrected.l50[0] - 49.0).abs() <= 1.2,
        "expected pilot-corrected L50 ~49 dB, got {}",
        corrected.l50[0]
    );

    // Bimodal front/courtyard cliff (42 dB vs 62 dB): even when stratified sample oversamples
    // the loud street (62.5 % vs true 50 %), CDF-domain correction avoids quantile cliff jumps.
    let mut bi_pilot_all = std::array::from_fn(|_| Distribution::empty(Resolution::MAP.bin_db));
    let mut bi_pilot_strat = std::array::from_fn(|_| Distribution::empty(Resolution::MAP.bin_db));
    let mut bi_full_strat = std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
    let q_p = steady_dist(42.0, Resolution::MAP.bin_db);
    let l_p = steady_dist(62.0, Resolution::MAP.bin_db);
    let q_f = steady_dist(42.0, Resolution::CLICK.bin_db);
    let l_f = steady_dist(62.0, Resolution::CLICK.bin_db);
    for period in 0..PERIODS {
        bi_pilot_all[period].add_scaled(&q_p, 0.55);
        bi_pilot_all[period].add_scaled(&l_p, 0.45);
        bi_pilot_strat[period].add_scaled(&q_p, 0.375);
        bi_pilot_strat[period].add_scaled(&l_p, 0.625);
        bi_full_strat[period].add_scaled(&q_f, 0.375);
        bi_full_strat[period].add_scaled(&l_f, 0.625);
    }
    let bi_corrected = pilot_corrected_percentiles(&bi_pilot_all, &bi_pilot_strat, &bi_full_strat);
    assert!(
        (bi_corrected.l50[0] - 42.0).abs() <= 1.0,
        "CDF correction on bimodal cliff must recover quiet median ~42 dB, got {}",
        bi_corrected.l50[0]
    );
    assert!(
        (bi_corrected.l10[0] - 62.0).abs() <= 1.0,
        "CDF correction on bimodal cliff must preserve loud L10 ~62 dB, got {}",
        bi_corrected.l10[0]
    );
}
