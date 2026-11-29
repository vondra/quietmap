//! Length-systematic perimeter-stratified wall sampling plan, within-stratum variance estimator
//! (with circular successive-differences fallback), and grouped visitor-row + aircraft + 6th-challenger
//! refinement rule.

use crate::candidates::DisplayRef;
use crate::place::io::DisplayCache;
use crate::place::pilot::{WallFinal, WallPilot};
use crate::rows::{Object, row_object};
use crate::selection::SplitMix;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tiles::sources::Layer;

/// Refine stratified walls (`8 -> 16`) when the empirical refinement trigger
/// (`2 * sqrt(design_variance)`: within-stratum sample variance, falling back to circular
/// successive differences when a stratum's picks collapse to one wall) exceeds 1.5 % of Nden or
/// 1.5 pp on any of the top 6 visitor rows (487-building measurement: Nden P95 1.00 % with
/// +0.05 % mean signed difference, and 99.6 % of the reference's top-5 shares within 2 pp).
const REFINE_TOLERANCE: f64 = 0.015;
/// Perimeter quarters used to spread stratified wall picks around every side of a building.
pub(crate) const PERIMETER_STRATA: usize = 4;
/// Systematic draws per incomplete perimeter quarter in Round 1 (8 walls) and Round 2 (16 walls).
pub(crate) const ROUND_ONE_PICKS_PER_STRATUM: usize = 2;
const ROUND_TWO_PICKS_PER_STRATUM: usize = 4;
/// Top visitor rows monitored for refinement: the 5 top contributors plus the 6th challenger.
const WATCHED_TOP_ROWS: usize = 6;

/// One perimeter quarter's sampling plan for a round.
#[derive(Clone, Debug)]
pub(crate) struct StratumPlan {
    /// All receiver indices belonging to this quarter (in canonical perimeter order).
    #[cfg(test)]
    pub members: Vec<usize>,
    /// Total normalised length weight of this quarter.
    pub stratum_weight: f64,
    /// True when every wall in this quarter is evaluated with its exact own weight.
    pub complete: bool,
    /// Ordered wall draws: every member once when `complete`, else `k` systematic PPS draws
    /// (allowing multiplicity on walls longer than one systematic step).
    pub picks: Vec<usize>,
}

impl StratumPlan {
    /// Per-draw `(receiver_index, weight)` pairs whose weights sum to `stratum_weight`.
    pub(crate) fn draw_weights(&self, weights: &[f64]) -> Vec<(usize, f64)> {
        if self.complete {
            self.picks.iter().map(|&rx| (rx, weights[rx])).collect()
        } else {
            let draw_weight = self.stratum_weight / self.picks.len() as f64;
            self.picks.iter().map(|&rx| (rx, draw_weight)).collect()
        }
    }

    /// Share of this stratum's wall length not observed by any pick (0 for complete strata).
    fn unobserved_fraction(&self, weights: &[f64]) -> f64 {
        if self.complete || self.stratum_weight <= 0.0 {
            return 0.0;
        }
        let observed: f64 = self
            .picks
            .iter()
            .copied()
            .collect::<BTreeSet<usize>>()
            .into_iter()
            .map(|rx| weights[rx])
            .sum();
        (1.0 - observed / self.stratum_weight).max(0.0)
    }
}

/// Partitions wall indices `0..weights.len()` into contiguous perimeter quarters by midpoint.
fn build_perimeter_strata(weights: &[f64]) -> Vec<(Vec<usize>, f64)> {
    let mut quarters: Vec<Vec<usize>> = vec![Vec::new(); PERIMETER_STRATA];
    let mut position = 0.0;
    for (rx, &weight) in weights.iter().enumerate() {
        let midpoint = position + 0.5 * weight;
        let quarter =
            ((midpoint * PERIMETER_STRATA as f64).floor() as usize).min(PERIMETER_STRATA - 1);
        quarters[quarter].push(rx);
        position += weight;
    }
    quarters
        .into_iter()
        .filter(|members| !members.is_empty())
        .map(|members| {
            let stratum_weight = members.iter().map(|&rx| weights[rx]).sum();
            (members, stratum_weight)
        })
        .collect()
}

/// Nested length-systematic PPS wall plan from a building-seeded random start per quarter.
/// Round 1 (`level == 1`, 2 draws/quarter) is a strict subset of Round 2 (`level == 2`, 4
/// draws/quarter) with zero corner fallback. Any quarter with `members.len() <= draws` is marked
/// complete and weighted by exact wall lengths.
pub(crate) fn nested_systematic_plan(weights: &[f64], seed: u64, level: usize) -> Vec<StratumPlan> {
    let target_draws = if level <= 1 {
        ROUND_ONE_PICKS_PER_STRATUM
    } else {
        ROUND_TWO_PICKS_PER_STRATUM
    };
    build_perimeter_strata(weights)
        .into_iter()
        .enumerate()
        .map(|(quarter_index, (members, stratum_weight))| {
            if members.len() <= target_draws {
                return StratumPlan {
                    #[cfg(test)]
                    members: members.clone(),
                    picks: members,
                    stratum_weight,
                    complete: true,
                };
            }
            let mut cumulative = Vec::with_capacity(members.len());
            let mut acc = 0.0;
            for &rx in &members {
                acc += weights[rx];
                cumulative.push(acc);
            }
            let mut rng =
                SplitMix(seed ^ ((quarter_index as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)));
            let start = rng.unit();
            let r1 = ROUND_ONE_PICKS_PER_STRATUM;
            let r2 = ROUND_TWO_PICKS_PER_STRATUM;
            let mut fractions: Vec<f64> = (0..r1).map(|k| (start + k as f64) / r1 as f64).collect();
            if level > 1 {
                let extra = r2 - r1;
                let half_step = 1.0 / (2.0 * r1 as f64);
                for k in 0..extra {
                    fractions.push((start / r1 as f64 + half_step + k as f64 / extra as f64) % 1.0);
                }
            }
            fractions.sort_by(f64::total_cmp);
            let picks: Vec<usize> = fractions
                .into_iter()
                .map(|fraction| {
                    let target = fraction * acc;
                    let idx = cumulative
                        .partition_point(|&bound| bound < target)
                        .min(members.len() - 1);
                    members[idx]
                })
                .collect();
            StratumPlan {
                #[cfg(test)]
                members,
                stratum_weight,
                complete: false,
                picks,
            }
        })
        .collect()
}

/// Empirical refinement trigger for the stratified systematic PPS difference estimator. Complete
/// strata contribute 0; incomplete strata with `>= 2` distinct picks use their within-stratum
/// sample variance so cross-corner differences between façade sides do not inflate the trigger; an
/// incomplete stratum whose picks collapsed onto a single long wall falls back to circular
/// neighbours (and pooled variance). Because systematic draws from one start can align with a
/// periodic pattern (e.g. alternating `[0, 8, 0, 8]` gives zero within-quarter variance for every
/// start), this is an empirical refinement trigger rather than a formal 2*SE error bound.
pub(crate) fn design_variance(
    plan: &[StratumPlan],
    weights: &[f64],
    value_at: impl Fn(usize) -> f64,
) -> f64 {
    if plan.iter().all(|stratum| stratum.complete) {
        return 0.0;
    }
    let mut needs_circular = false;
    let mut total_variance = 0.0;
    for stratum in plan {
        if stratum.complete {
            continue;
        }
        let unobs = stratum.unobserved_fraction(weights);
        if unobs <= 0.0 {
            continue;
        }
        let distinct: BTreeSet<usize> = stratum.picks.iter().copied().collect();
        if distinct.len() <= 1 {
            needs_circular = true;
            continue;
        }
        let k = stratum.picks.len() as f64;
        let values: Vec<f64> = stratum.picks.iter().map(|&rx| value_at(rx)).collect();
        let mean = values.iter().sum::<f64>() / k;
        let within_s2 = values.iter().map(|&v| (v - mean).powi(2)).sum::<f64>() / (k - 1.0);
        total_variance += unobs * stratum.stratum_weight * stratum.stratum_weight * within_s2 / k;
    }
    if !needs_circular {
        return total_variance;
    }

    let mut ring_walls: Vec<usize> = Vec::new();
    for stratum in plan {
        for &rx in &stratum.picks {
            if ring_walls.last().copied() != Some(rx) {
                ring_walls.push(rx);
            }
        }
    }
    if ring_walls.len() > 1 && ring_walls.first() == ring_walls.last() {
        ring_walls.pop();
    }
    if ring_walls.len() < 2 {
        return f64::INFINITY;
    }
    let ring_len = ring_walls.len();
    let position_of: HashMap<usize, usize> = ring_walls
        .iter()
        .enumerate()
        .map(|(pos, &rx)| (rx, pos))
        .collect();
    let ring_values: Vec<f64> = ring_walls.iter().map(|&rx| value_at(rx)).collect();
    let local_s2_at = |pos: usize| -> f64 {
        let prev = ring_values[(pos + ring_len - 1) % ring_len];
        let curr = ring_values[pos];
        let next = ring_values[(pos + 1) % ring_len];
        ((curr - prev).powi(2) + (next - curr).powi(2)) / 4.0
    };
    let pooled_s2: f64 = (0..ring_len).map(local_s2_at).sum::<f64>() / ring_len as f64;

    for stratum in plan {
        if stratum.complete {
            continue;
        }
        let unobs = stratum.unobserved_fraction(weights);
        if unobs <= 0.0 {
            continue;
        }
        let distinct: BTreeSet<usize> = stratum.picks.iter().copied().collect();
        if distinct.len() <= 1 {
            let rx = *distinct.iter().next().expect("non-empty picks");
            let local_s2 = local_s2_at(position_of[&rx]).max(pooled_s2);
            total_variance += unobs * stratum.stratum_weight * stratum.stratum_weight * local_s2;
        }
    }
    total_variance
}

/// Visitor-level row tracked by the stratified refinement stop rule (grouped ground objects plus
/// the single aircraft row).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WatchedRow {
    Aircraft,
    Ground(Object),
}

/// Maps every ground `group_key` appearing in `pilots` or `completed` to its grouped visitor row.
pub(crate) fn build_row_map(
    pilots: &[WallPilot],
    completed: &BTreeMap<usize, WallFinal>,
    cache: &DisplayCache<'_>,
) -> Result<HashMap<u64, WatchedRow>, String> {
    let mut displays: BTreeMap<u64, (DisplayRef, Layer)> = BTreeMap::new();
    for pilot in pilots {
        for (&key, contributor) in &pilot.contributors {
            displays
                .entry(key)
                .or_insert((contributor.display, contributor.layer));
        }
    }
    for wall in completed.values() {
        for (&key, contributor) in &wall.contributors {
            displays
                .entry(key)
                .or_insert((contributor.display, contributor.layer));
        }
    }
    let mut row_of_key = HashMap::with_capacity(displays.len());
    for (key, (display, layer)) in displays {
        let record = cache.record(display, layer)?;
        row_of_key.insert(key, WatchedRow::Ground(row_object(layer, key, &record)));
    }
    Ok(row_of_key)
}

/// Checks whether Round 1 needs refinement to Round 2 by monitoring headline Nden and the top 6
/// visitor rows (grouped ground objects + aircraft row, with the 6th as challenger).
pub(crate) fn needs_refinement(
    plan: &[StratumPlan],
    weights: &[f64],
    pilots: &[WallPilot],
    completed: &BTreeMap<usize, WallFinal>,
    row_of_key: &HashMap<u64, WatchedRow>,
) -> bool {
    let pilot_mean_nden: f64 = weights
        .iter()
        .enumerate()
        .map(|(rx, &weight)| weight * pilots[rx].total_nden)
        .sum();
    let nden_diff = |rx: usize| completed[&rx].loudness.nden_sone - pilots[rx].total_nden;
    let nden_correction: f64 = plan
        .iter()
        .flat_map(|stratum| stratum.draw_weights(weights))
        .map(|(rx, draw_w)| draw_w * nden_diff(rx))
        .sum();
    let est_nden = (pilot_mean_nden + nden_correction).max(0.0);
    let var_nden = design_variance(plan, weights, nden_diff);
    if 2.0 * var_nden.sqrt() > REFINE_TOLERANCE * est_nden {
        return true;
    }
    if est_nden <= 0.0 {
        return false;
    }

    let mut pilot_rows: Vec<BTreeMap<WatchedRow, f64>> = vec![BTreeMap::new(); pilots.len()];
    let mut estimated_rows: BTreeMap<WatchedRow, f64> = BTreeMap::new();
    for (rx, (pilot, &weight)) in pilots.iter().zip(weights).enumerate() {
        if pilot.aircraft_amount > 0.0 {
            *pilot_rows[rx].entry(WatchedRow::Aircraft).or_default() += pilot.aircraft_amount;
            *estimated_rows.entry(WatchedRow::Aircraft).or_default() +=
                weight * pilot.aircraft_amount;
        }
        for (&key, &amount) in &pilot.group_amount {
            if let Some(row) = row_of_key.get(&key) {
                *pilot_rows[rx].entry(row.clone()).or_default() += amount;
                *estimated_rows.entry(row.clone()).or_default() += weight * amount;
            }
        }
    }
    let mut full_rows: HashMap<usize, BTreeMap<WatchedRow, f64>> =
        HashMap::with_capacity(completed.len());
    for (&rx, wall) in completed {
        let mut by_row: BTreeMap<WatchedRow, f64> = BTreeMap::new();
        let aircraft_amount = wall.loudness.nden_sone * wall.aircraft_share;
        if aircraft_amount > 0.0 {
            by_row.insert(WatchedRow::Aircraft, aircraft_amount);
        }
        for (&key, &share) in &wall.group_shares {
            if let Some(row) = row_of_key.get(&key) {
                *by_row.entry(row.clone()).or_default() += wall.loudness.nden_sone * share;
            }
        }
        full_rows.insert(rx, by_row);
    }
    for stratum in plan {
        for (rx, draw_w) in stratum.draw_weights(weights) {
            let full = &full_rows[&rx];
            let pilot = &pilot_rows[rx];
            let all_rows: BTreeSet<&WatchedRow> = full.keys().chain(pilot.keys()).collect();
            for row in all_rows {
                let full_val = full.get(row).copied().unwrap_or(0.0);
                let pilot_val = pilot.get(row).copied().unwrap_or(0.0);
                *estimated_rows.entry(row.clone()).or_default() += draw_w * (full_val - pilot_val);
            }
        }
    }
    let mut ranked: Vec<(WatchedRow, f64)> = estimated_rows.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.truncate(WATCHED_TOP_ROWS);

    for (row, _) in &ranked {
        let var_row = design_variance(plan, weights, |rx| {
            let full_val = full_rows[&rx].get(row).copied().unwrap_or(0.0);
            let pilot_val = pilot_rows[rx].get(row).copied().unwrap_or(0.0);
            full_val - pilot_val
        });
        if 2.0 * var_row.sqrt() > REFINE_TOLERANCE * est_nden {
            return true;
        }
    }
    false
}
