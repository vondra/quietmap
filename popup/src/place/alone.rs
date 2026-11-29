//! Standalone per-row and per-part loudness (`nden_sone`) and pass-rate attachment for buildings.
//! Stratified buildings apply one paired-difference estimator across all `M` pilot walls in sone
//! units (`max(0, pilot_all + (full_strat - pilot_strat))`). The unclamped paired difference is
//! unbiased for a fixed sample design and fixed pilot proxy, while clamping at zero prevents
//! negative loudness (introducing upward bias when sample estimates overshoot zero). The pilot
//! proxy shifts each part's merged relative-level shape (least slant over walls, no per-wall
//! weather) by wall energy and combines multi-part rows via a per-period Zwicker power-sum
//! (`p = log2(10)`) before `day()`, avoiding `M`-wall Kurze integrations and convolutions while
//! adding disjoint periods (day-only + night-only) linearly.

use crate::loudness::{day, loudness, own_nden};
use crate::percentiles::{Line, Passes, Resolution, distributions_of, passes_at_with};
use crate::place::pilot::{WallFinal, WallPilot};
use crate::rows::Row;
use crate::update::Contributor;
use physics::bands::{PERIOD_PENALTY_DB, PERIODS, lden_energy};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use tiles::sources::Layer;

/// Pre-binned relative-level pass distribution (`rel_db = level_db - mean_db`, `share`) of one
/// part built once from its merged building contributor (minimum slant across walls, empty weather)
/// and shifted by `10 * log10(wall_energy)` on each pilot wall as a fast variance-reduction proxy.
struct OwnShape {
    bins: [Vec<(f64, f64)>; PERIODS],
}

impl OwnShape {
    fn of(part: &Contributor, passes: &Passes) -> Self {
        let line = Line::of(&part.group(), passes);
        let bins = std::array::from_fn(|period| {
            let base_e = part.energy[period];
            if base_e <= 0.0 {
                return vec![(0.0, 1.0)];
            }
            let Some(line) = &line else {
                return vec![(0.0, 1.0)];
            };
            let base_db = 10.0 * base_e.log10();
            let mut hist: BTreeMap<i32, (f64, f64)> = BTreeMap::new();
            line.own_levels(period, 0.0, &mut |level_db, share| {
                let rel_db = level_db - base_db;
                let key = (rel_db * 2.0).round() as i32;
                let entry = hist.entry(key).or_insert((0.0, 0.0));
                entry.0 += share * rel_db;
                entry.1 += share;
            });
            hist.into_values()
                .filter(|&(_, share)| share > 0.0)
                .map(|(weighted, share)| (weighted / share, share))
                .collect()
        });
        Self { bins }
    }

    fn eval_periods(
        &self,
        energy: [f64; PERIODS],
        curves: &[crate::loudness::Curve; PERIODS],
    ) -> [f64; PERIODS] {
        std::array::from_fn(|period| {
            let e = energy[period];
            if e <= 0.0 {
                return 0.0;
            }
            let base_db = 10.0 * e.log10() + PERIOD_PENALTY_DB[period];
            let mut sum = 0.0;
            for &(rel_db, share) in &self.bins[period] {
                sum += share * curves[period].at(base_db + rel_db);
            }
            sum
        })
    }
}

/// Standalone loudness of one part at one wall using `own_nden` (exact single-source formula).
fn part_alone_sone(
    contributor: &Contributor,
    passes: &Passes,
    layer_curves: &[(Layer, [crate::loudness::Curve; PERIODS])],
) -> f64 {
    let Some((_, curves)) = layer_curves
        .iter()
        .find(|(layer, _)| *layer == contributor.layer)
    else {
        return 0.0;
    };
    let line = Line::of(&contributor.group(), passes);
    match &line {
        Some(line) => own_nden(Some(line), [0.0; PERIODS], curves),
        None => own_nden(None, contributor.energy, curves),
    }
}

/// Standalone loudness of a multi-part row at one wall from its contributors there.
fn multi_part_alone_sone(
    parts: &[Contributor],
    part_passes: &[Passes],
    wall_contributors: &BTreeMap<u64, Contributor>,
    layer_curves: &[(Layer, [crate::loudness::Curve; PERIODS])],
) -> f64 {
    let mut lines = Vec::new();
    let mut steady = [0.0; PERIODS];
    let mut loudest_layer: Option<(f64, Layer)> = None;
    for (part, passes) in parts.iter().zip(part_passes) {
        let Some(contributor) = wall_contributors.get(&part.group_key) else {
            continue;
        };
        let line = Line::of(&contributor.group(), passes);
        let energy_lden = lden_energy(&contributor.energy);
        if loudest_layer.is_none_or(|(best, _)| energy_lden > best) {
            loudest_layer = Some((energy_lden, part.layer));
        }
        match line {
            Some(line) => lines.push(line),
            None => {
                for (sum, &val) in steady.iter_mut().zip(&contributor.energy) {
                    *sum += val;
                }
            }
        }
    }
    let Some((_, layer)) = loudest_layer else {
        return 0.0;
    };
    let Some((_, curves)) = layer_curves.iter().find(|(l, _)| *l == layer) else {
        return 0.0;
    };
    if lines.is_empty() {
        return own_nden(None, steady, curves);
    }
    let dist = distributions_of(&lines, steady, Resolution::CLICK);
    loudness(&dist, curves).nden_sone
}

/// Single paired-difference estimator in sone units across all `M` pilot walls:
/// `max(0, pilot_all + (full_strat - pilot_strat))`.
/// Uses one formula everywhere so pilot-only rows (`full_strat == pilot_strat == 0`) read
/// `pilot_all` on building curves with no threshold jumps.
fn paired_alone_sone(full_strat: f64, pilot_all: f64, pilot_strat: f64) -> f64 {
    (pilot_all + (full_strat - pilot_strat)).max(0.0)
}

/// Per-period Zwicker power-sum exponent (`p = log2(10) = 1 / log10(2)`): approximates combining
/// multiple parts within the same period (+3 dB for two equal steady parts) on the pilot without
/// running `M`-wall distribution convolutions, while disjoint periods (day-only + night-only) add
/// linearly through `day()`.
const LOUDNESS_POWER: f64 = std::f64::consts::LOG2_10;
const INV_LOUDNESS_POWER: f64 = 1.0 / LOUDNESS_POWER;

/// Computes standalone per-row and per-part loudness in sone. Completed walls use `own_nden` for
/// single parts and `multi_part_alone_sone` at `Resolution::CLICK` for multi-part rows. On
/// stratified buildings (`pilots` non-empty), applies `paired_alone_sone` across all `M` pilot
/// walls using `OwnShape` and per-period power-sum; on census/exact buildings (`pilots` empty),
/// sums directly across `walls`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn score_building_rows(
    rows: &mut [Row],
    displays: &HashMap<u64, serde_json::Value>,
    walls: &[WallFinal],
    wall_weights: &HashMap<usize, f64>,
    pilots: &[WallPilot],
    pilot_layer_curves: &[(Layer, [crate::loudness::Curve; PERIODS])],
    place_weights: &[f64],
) {
    let use_pilot = !pilots.is_empty() && !pilot_layer_curves.is_empty();
    rows.par_iter_mut().for_each(|row| {
        let multi = row.parts.len() > 1;
        let mut pilot_period_pow = if use_pilot && multi {
            vec![[0.0f64; PERIODS]; pilots.len()]
        } else {
            Vec::new()
        };
        let mut part_passes = Vec::with_capacity(row.parts.len());
        for part in &mut row.parts {
            let display = &displays[&part.group_key];
            let passes = Passes::read(part.layer, display);
            part.heard = passes_at_with(part, display, &passes);
            let mut full_strat = 0.0;
            for wall in walls {
                let Some(contributor) = wall.contributors.get(&part.group_key) else {
                    continue;
                };
                let weight = wall_weights.get(&wall.rx).copied().unwrap_or(0.0);
                full_strat += weight * part_alone_sone(contributor, &passes, &wall.layer_curves);
            }
            let sum_sone = if use_pilot {
                let pilot_curves = pilot_layer_curves
                    .iter()
                    .find(|(layer, _)| *layer == part.layer)
                    .map(|(_, curves)| curves);
                let (mut pilot_all, mut pilot_strat) = (0.0, 0.0);
                if let Some(curves) = pilot_curves {
                    let shape = OwnShape::of(part, &passes);
                    for (rx, (pilot, &place_w)) in pilots.iter().zip(place_weights).enumerate() {
                        let Some(c) = pilot.contributors.get(&part.group_key) else {
                            continue;
                        };
                        let per = shape.eval_periods(c.energy, curves);
                        let val = day(per);
                        if multi {
                            for (slot, sone_p) in pilot_period_pow[rx].iter_mut().zip(per) {
                                if sone_p > 0.0 {
                                    *slot += sone_p.powf(LOUDNESS_POWER);
                                }
                            }
                        }
                        pilot_all += place_w * val;
                        if let Some(&draw_w) = wall_weights.get(&rx) {
                            pilot_strat += draw_w * val;
                        }
                    }
                }
                paired_alone_sone(full_strat, pilot_all, pilot_strat)
            } else {
                full_strat
            };
            part.nden_sone = Some(sum_sone);
            part_passes.push(passes);
        }
        row.nden_sone = if !multi {
            row.parts[0].nden_sone
        } else {
            let mut full_strat = 0.0;
            for wall in walls {
                let weight = wall_weights.get(&wall.rx).copied().unwrap_or(0.0);
                full_strat += weight
                    * multi_part_alone_sone(
                        &row.parts,
                        &part_passes,
                        &wall.contributors,
                        &wall.layer_curves,
                    );
            }
            let sum_sone = if use_pilot {
                let (mut pilot_all, mut pilot_strat) = (0.0, 0.0);
                for (rx, (pow_per, &place_w)) in
                    pilot_period_pow.iter().zip(place_weights).enumerate()
                {
                    let combined = pow_per.map(|s| {
                        if s > 0.0 {
                            s.powf(INV_LOUDNESS_POWER)
                        } else {
                            0.0
                        }
                    });
                    let val = day(combined);
                    if val <= 0.0 {
                        continue;
                    }
                    pilot_all += place_w * val;
                    if let Some(&draw_w) = wall_weights.get(&rx) {
                        pilot_strat += draw_w * val;
                    }
                }
                paired_alone_sone(full_strat, pilot_all, pilot_strat)
            } else {
                full_strat
            };
            Some(sum_sone)
        };
    });
}

#[cfg(test)]
#[path = "alone_tests.rs"]
mod tests;
