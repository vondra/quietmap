//! Each row's share of the click's loudness: every moment's loudness shared among the sources by
//! their A-weighted energy at that moment, summed over the moments as Nden sums them, so the shares
//! add up to the whole (the rows' own Nden do not: two equal steady roads each read about 0.8 of
//! their sum alone). The moments are those of the level distributions ([`crate::percentiles`]):
//! each weather state of a period with every moving line at one of its levels over what holds
//! steady, the flows at the period's mean (the hours' profile moved the last row's Nden by 1.7 % at
//! most, 2026-10-09). A moving line's part comes from two passes over the lines: forward, the
//! distribution of the moments before it; backward, the loudness per energy the lines after it
//! leave in expectation. What holds steady takes its energy's part of every moment.

use crate::distribution::Distribution;
use crate::loudness::Curve;
use crate::percentiles::{Line, Resolution, Shape, WEATHER_STATES, at_mean_flow, moment};
use crate::selection::LayerSelection;
use crate::update::Contributor;
use physics::bands::{PERIOD_HOURS, PERIOD_PENALTY_DB, PERIODS};
use rayon::prelude::*;
use std::collections::HashMap;
use tiles::sources::Layer;

/// The shares of the visitor's list, fractions of the whole: each listed contributor's, the
/// aircraft row's and the last row's (everything else).
#[derive(Debug, Clone, PartialEq)]
pub struct RowShares {
    pub listed: Vec<f64>,
    pub aircraft: f64,
    pub rest: f64,
}

/// The shares of `listed` (the ground contributors the list names, in order), the aircraft layer
/// (its flights and its airports' ground operations) and the rest, from the click's lines and what
/// they leave steady ([`crate::percentiles::click_lines`]).
pub fn row_shares(
    selections: &[LayerSelection],
    listed: &[&Contributor],
    (lines, remainder): (&[Line], [f64; PERIODS]),
    curves: &[Curve; PERIODS],
) -> RowShares {
    row_shares_inner(
        selections,
        listed,
        (lines, remainder),
        curves,
        Resolution::CLICK.bin_db,
        true,
    )
}

/// Same share decomposition at a caller-chosen level bin width (used with `Resolution::MAP.bin_db`
/// for the multi-wall building pilot, already parallelised across walls).
pub(crate) fn row_shares_at_bin_db(
    selections: &[LayerSelection],
    listed: &[&Contributor],
    (lines, remainder): (&[Line], [f64; PERIODS]),
    curves: &[Curve; PERIODS],
    bin_db: f64,
) -> RowShares {
    row_shares_inner(
        selections,
        listed,
        (lines, remainder),
        curves,
        bin_db,
        false,
    )
}

fn row_shares_inner(
    selections: &[LayerSelection],
    listed: &[&Contributor],
    (lines, remainder): (&[Line], [f64; PERIODS]),
    curves: &[Curve; PERIODS],
    bin_db: f64,
    parallel: bool,
) -> RowShares {
    let mut lines = lines.to_vec();
    at_mean_flow(&mut lines);
    let (aircraft, rest) = (listed.len(), listed.len() + 1);
    let rows: HashMap<u64, usize> = listed
        .iter()
        .enumerate()
        .map(|(row, contributor)| (contributor.group_key, row))
        .collect();
    let aircraft_layer = selections
        .iter()
        .find(|selection| selection.layer == Layer::Aircraft);
    // The flights' line has no contributor; the airports' ground operations are the aircraft row's.
    let owners: Vec<usize> = lines
        .iter()
        .map(|line| match rows.get(&line.key) {
            Some(&row) => row,
            None if line.key == u64::MAX => aircraft,
            None if aircraft_layer
                .is_some_and(|layer| layer.contributors.contains_key(&line.key)) =>
            {
                aircraft
            }
            None => rest,
        })
        .collect();
    // What holds steady outside the lines: a listed row without a line its energy, the aircraft
    // layer what its flights and lines leave of it, the rest the remainder.
    let mut steady: Vec<[f64; PERIODS]> = listed
        .iter()
        .map(|contributor| contributor.energy)
        .collect();
    steady.extend([[0.0; PERIODS]; 2]);
    for &owner in owners.iter().filter(|&&owner| owner < aircraft) {
        steady[owner] = [0.0; PERIODS];
    }
    let aircraft_energy = aircraft_layer.map_or([0.0; PERIODS], |layer| layer.answer_energy());
    for period in 0..PERIODS {
        let in_lines: f64 = lines
            .iter()
            .zip(&owners)
            .filter(|(_, owner)| **owner == aircraft)
            .map(|(line, _)| line.energy[period])
            .sum();
        steady[aircraft][period] = (aircraft_energy[period] - in_lines).max(0.0);
        let named: f64 = steady[..rest].iter().map(|energy| energy[period]).sum();
        steady[rest][period] = (remainder[period] - named).max(0.0);
    }
    let shares = loudness_shares_inner(&lines, &owners, &steady, curves, bin_db, parallel);
    let whole: f64 = shares.iter().sum();
    let fraction = |share: f64| if whole > 0.0 { share / whole } else { 0.0 };
    RowShares {
        listed: shares[..listed.len()]
            .iter()
            .map(|&share| fraction(share))
            .collect(),
        aircraft: fraction(shares[aircraft]),
        rest: fraction(shares[rest]),
    }
}

/// The loudness each owner makes (sone as in Nden: the periods over their hours with the evening
/// and night penalties): the `lines`' by their `owners` (one each) and `steady` per owner.
pub fn loudness_shares(
    lines: &[Line],
    owners: &[usize],
    steady: &[[f64; PERIODS]],
    curves: &[Curve; PERIODS],
) -> Vec<f64> {
    loudness_shares_inner(
        lines,
        owners,
        steady,
        curves,
        Resolution::CLICK.bin_db,
        true,
    )
}

fn loudness_shares_inner(
    lines: &[Line],
    owners: &[usize],
    steady: &[[f64; PERIODS]],
    curves: &[Curve; PERIODS],
    bin_db: f64,
    parallel: bool,
) -> Vec<f64> {
    let means: Vec<Vec<[f64; WEATHER_STATES]>> = (0..PERIODS)
        .map(|period| lines.iter().map(|line| line.state_means(period)).collect())
        .collect();
    // The lines at their mean flow every hour (`at_mean_flow`): one shape a period.
    let shapes: Vec<Vec<Option<Shape>>> = (0..PERIODS)
        .map(|period| lines.iter().map(|line| line.shape(period, 1.0)).collect())
        .collect();
    let mut tasks: Vec<(usize, Vec<f64>)> = Vec::with_capacity(PERIODS * WEATHER_STATES);
    let mut task_of = [[0usize; WEATHER_STATES]; PERIODS];
    let mut state_means_buf = Vec::with_capacity(lines.len());
    for period in 0..PERIODS {
        let period_start = tasks.len();
        for (state, slot) in task_of[period].iter_mut().enumerate() {
            state_means_buf.clear();
            state_means_buf.extend(means[period].iter().map(|m| m[state]));
            if let Some(offset) = tasks[period_start..]
                .iter()
                .position(|(_, m)| m == &state_means_buf)
            {
                *slot = period_start + offset;
            } else {
                *slot = tasks.len();
                tasks.push((period, state_means_buf.clone()));
            }
        }
    }
    let factors = vec![1.0; lines.len()];
    let run_task = |(period, state_means): &(usize, Vec<f64>)| -> Vec<f64> {
        moment_shares(
            (lines, state_means, &factors, owners),
            &shapes[*period],
            steady,
            &curves[*period],
            *period,
            bin_db,
        )
    };
    let unique_parts: Vec<Vec<f64>> = if parallel {
        tasks.par_iter().map(run_task).collect()
    } else {
        tasks.iter().map(run_task).collect()
    };
    (0..steady.len())
        .map(|owner| {
            let mut total = 0.0;
            for (period, state_tasks) in task_of.iter().enumerate() {
                let weight = PERIOD_HOURS[period] / 24.0 / WEATHER_STATES as f64;
                for &task_idx in state_tasks {
                    total += weight * unique_parts[task_idx][owner];
                }
            }
            total
        })
        .collect()
}

/// The owners' loudness over the moments of one weather state of `period`, the lines' `shapes`
/// then.
fn moment_shares(
    (lines, state_means, factors, owners): (&[Line], &[f64], &[f64], &[usize]),
    shapes: &[Option<Shape>],
    steady: &[[f64; PERIODS]],
    curve: &Curve,
    period: usize,
    bin_db: f64,
) -> Vec<f64> {
    let total_steady: f64 = steady.iter().map(|energy| energy[period]).sum();
    let moment = moment(lines, shapes, (state_means, factors), total_steady, period);
    // Forward: the moments before each moving line, from what holds steady.
    let mut before = Vec::with_capacity(moment.moving.len() + 1);
    before.push(Distribution::steady(bin_db, moment.floor));
    if let Some((&(_, values, mean), rest)) = moment.moving.split_first() {
        before.push(Distribution::from_steady_and_line(
            bin_db,
            moment.floor,
            (values, mean),
        ));
        for &(_, values, mean) in rest {
            let next = before[before.len() - 1].with_line((values, mean));
            before.push(next);
        }
    }
    // The loudness per energy at the end, by its bin; silence makes none.
    let penalty = PERIOD_PENALTY_DB[period];
    let bins = before[0].bin_count();
    let has_silence = before[0].silent > 0.0;
    let mut after = vec![0.0; bins];
    let mut after_silent = 0.0;
    let mut per_energy_mean = 0.0;
    for (bin, intensity, share) in before[before.len() - 1].bins() {
        after[bin] = curve.at(10.0 * intensity.log10() + penalty) / intensity;
        per_energy_mean += share * after[bin];
    }
    let mut shares = vec![0.0; steady.len()];
    // Backward: each moving line's energy times the loudness per energy its moments end in.
    let mut next = vec![0.0; bins];
    for (position, &(line, values, mean)) in moment.moving.iter().enumerate().rev() {
        let prefix = &before[position];
        let mut own = 0.0;
        // From a moment at `intensity`: the loudness per energy expected at the end, and the
        // line's energy times it.
        let step = |intensity: f64| {
            let (mut expected, mut owned) = (0.0, 0.0);
            prefix.runs(intensity, (values, mean), &mut |bin, [shares, weighted]| {
                let per_energy = bin.map_or(after_silent, |bin| after[bin]);
                expected += shares * per_energy;
                owned += weighted * per_energy;
            });
            (expected, owned)
        };
        for (bin, intensity, share) in prefix.bins() {
            let (expected, owned) = step(intensity);
            next[bin] = expected;
            own += share * owned;
        }
        if has_silence {
            let (expected_silent, owned_silent) = step(0.0);
            own += prefix.silent * owned_silent;
            after_silent = expected_silent;
        }
        shares[owners[line]] += own;
        std::mem::swap(&mut after, &mut next);
    }
    for (owner, energy) in steady.iter().enumerate() {
        shares[owner] += energy[period] * per_energy_mean;
    }
    for &(line, mean) in &moment.holding {
        shares[owners[line]] += mean * per_energy_mean;
    }
    shares
}

#[cfg(test)]
#[path = "shares_tests.rs"]
mod tests;
