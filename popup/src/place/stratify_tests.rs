//! Unit tests for nested length-systematic stratification, variance, single-pass energy clamping,
//! and grouped refinement (aircraft and 6th challenger).

use super::*;
use crate::place::stratify_plan::{
    WatchedRow, design_variance, needs_refinement, nested_systematic_plan,
};
use crate::rows::Object;

fn energy_contributor(key: u64, energy: [f64; PERIODS]) -> crate::update::Contributor {
    let mut c =
        crate::percentiles::tests::contributor(key, tiles::sources::Layer::Road, 50.0, 10.0);
    c.energy = energy;
    c
}

fn test_pilot(total_nden: f64, aircraft_amount: f64, groups: &[(u64, f64)]) -> WallPilot {
    WallPilot {
        total_nden,
        mean_sone: [total_nden; PERIODS],
        distributions: std::array::from_fn(|_| {
            Distribution::empty(crate::place::pilot::PILOT_RESOLUTION.bin_db)
        }),
        layer_nden: [0.0; 6],
        group_amount: groups.iter().copied().collect(),
        contributors: groups
            .iter()
            .map(|&(k, a)| (k, energy_contributor(k, [a * 100.0; PERIODS])))
            .collect(),
        aircraft_amount,
        rest_amount: 0.0,
        lden_energy: 0.0,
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
        contributors: group_energies
            .iter()
            .map(|&(k, e)| (k, energy_contributor(k, e)))
            .collect(),
        aircraft_share,
        rest_share: 0.0,
        energy: [0.0; PERIODS],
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
    p0.contributors
        .insert(1, energy_contributor(1, [6.0; PERIODS]));
    let mut p1 = test_pilot(10.0, 0.0, &[(1, 1.0)]);
    p1.contributors
        .insert(1, energy_contributor(1, [0.0; PERIODS]));
    let mut p2 = test_pilot(10.0, 0.0, &[(1, 1.0)]);
    p2.contributors
        .insert(1, energy_contributor(1, [0.0; PERIODS]));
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
        BTreeMap::new(),
    );
    let energy_after = reduced.energy_override[&1][0];
    assert!(
        energy_after.abs() < 1e-12,
        "clamping once after all strata must yield 0.0, got {energy_after}"
    );

    // Aircraft row variance alone triggers Round 2: ground row 1 stays constant at 0.6 (6.0 sone)
    // and total Nden stays constant at 10.0 on every wall while aircraft trades off against
    // unwatched `rest_share`, so dropping `WatchedRow::Aircraft` from refinement fails this test.
    let w16 = vec![1.0 / 16.0; 16];
    let plan_r1 = nested_systematic_plan(&w16, 7, 1);
    let pilots_ac: Vec<WallPilot> = (0..16)
        .map(|_| test_pilot(10.0, 2.0, &[(1, 6.0)]))
        .collect();
    let mut comp_ac = BTreeMap::new();
    for (idx, rx) in plan_r1
        .iter()
        .flat_map(|s| s.picks.iter().copied())
        .enumerate()
    {
        let ac_share = if idx % 2 == 0 { 0.4 } else { 0.0 };
        comp_ac.insert(rx, test_wall(rx, 10.0, ac_share, &[(1, 0.6)], &[]));
    }
    let mut row_map = HashMap::new();
    row_map.insert(1, WatchedRow::Ground(Object::Group(1)));
    assert!(
        needs_refinement(&plan_r1, &w16, &pilots_ac, &comp_ac, &row_map),
        "aircraft variance alone must trigger Round 2 refinement"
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
