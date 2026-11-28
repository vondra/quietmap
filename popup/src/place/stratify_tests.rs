//! Unit tests for nested length-systematic stratification, variance, single-pass energy clamping,
//! grouped refinement, and pilot-corrected building percentiles.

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
        group_displays: BTreeMap::new(),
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
    let diffs: Vec<f64> = (0..16)
        .map(|i| if i % 2 == 1 { 4.0 } else { 0.0 })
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
        positive_var > 150,
        "expected variance > 0 on most seeds, got {positive_var}"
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
fn energy_clamping_runs_once_after_all_strata_and_refinement_watches_aircraft_and_sixth_row() {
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
    let reduced = combine_stratified(&clamp_plan, &w3, [true; 6], &[p0, p1, p2], completed);
    let energy_after = reduced.energy_override.unwrap()[&1][0];
    assert!(
        energy_after.abs() < 1e-12,
        "clamping once after all strata must yield 0.0, got {energy_after}"
    );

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
}

#[test]
fn pilot_corrected_percentiles_cancel_wall_sampling_skew() {
    let steady_dist = |level_db: f64, bin_db: f64| -> Distribution {
        let mut d = Distribution::empty(bin_db);
        d.silent = 1.0;
        d.over(physics::bands::energy(level_db))
    };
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
    let raw_sampled = Percentiles::of(&full_strat);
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
