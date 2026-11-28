//! Unbiased PPS sampling over the remaining `(piece, receiver)` pairs and unexpanded pieces of
//! one layer after the deterministic lazy-heap prefix in `place::select`.

use crate::candidates::{Attributes, Candidate};
use crate::evaluate::{Received, Receiver, Scratch, period_sums};
use crate::place::Place;
use crate::place::queue::{LazyPairQueue, PairCand};
use crate::place::select::{
    PlaceLayer, QUIET_LAYER_RATIO, QUIET_OMITTED_FRACTION, QUIET_TOLERANCE, eval_pair,
};
use crate::selection::SplitMix;
use physics::bands::{PERIODS, lden_energy};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};

/// Certain pairs promoted per sampling round on audible vs quiet layers (prevents high-weight
/// outliers from inflating Hansen-Hurwitz variance while keeping quiet rounds cheap).
const AUDIBLE_CERTAIN_STEP: usize = 256;
const QUIET_CERTAIN_STEP: usize = 32;
/// Initial PPS draws per round on audible vs quiet layers.
const AUDIBLE_INITIAL_DRAWS: usize = 256;
const QUIET_INITIAL_DRAWS: usize = 128;
/// Maximum PPS draws per ring on audible vs quiet layers (487-building check: keeps headline
/// Lden within 0.037 dB P95 / 0.095 dB max while bounding dense-city tail work).
const AUDIBLE_MAX_DRAWS: usize = 4_096;
const QUIET_MAX_DRAWS: usize = 2_048;

/// Checks whether cumulative variance across all rings so far satisfies `2 * SE <= tol * answer`
/// in every period.
fn cumulative_converged(
    prior_variance: [f64; PERIODS],
    current_variance: [f64; PERIODS],
    answer: [f64; PERIODS],
    tol: f64,
) -> bool {
    (0..PERIODS).all(|period| {
        let cumulative_var = prior_variance[period] + current_variance[period];
        2.0 * cumulative_var.sqrt() <= tol * answer[period]
    })
}

/// Records the remaining unproved bound into `omitted_carry` for every period that stopped at the
/// draw cap without satisfying tolerance, so published uncertainty reflects the cap.
fn record_cap_uncertainty(
    omitted_carry: &mut [f64; PERIODS],
    prior_variance: [f64; PERIODS],
    current_variance: [f64; PERIODS],
    mean: [f64; PERIODS],
    answer: [f64; PERIODS],
    remaining_bound: [f64; PERIODS],
    tol: f64,
) {
    for period in 0..PERIODS {
        let cumulative_var = prior_variance[period] + current_variance[period];
        if 2.0 * cumulative_var.sqrt() > tol * answer[period] {
            omitted_carry[period] += (remaining_bound[period] - mean[period]).max(0.0);
        }
    }
}

/// Evaluates individual certain pairs from `queue` and takes PPS draws from remaining heap pairs
/// and unexpanded pieces (one wall per unexpanded draw, zero bulk `M`-wall expansion) until the
/// cumulative Hansen-Hurwitz 2*SE across all rings falls within `tol`, or the draw cap is reached.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_place_rest(
    layer: &mut PlaceLayer,
    queue: &mut LazyPairQueue<'_>,
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    attributes: &Attributes,
    mut quiet: bool,
    mut tol: f64,
    mut omitted_frac: f64,
    known_total_lden: f64,
    seed: u64,
) -> Result<(), String> {
    let mut unexpanded_prefix = Vec::with_capacity(queue.unexpanded_len + 1);
    unexpanded_prefix.push(0.0);
    for candidate in &queue.pieces[..queue.unexpanded_len] {
        unexpanded_prefix.push(*unexpanded_prefix.last().unwrap() + candidate.order.max(0.0));
    }
    let mut cumulative_weights = Vec::with_capacity(place.receivers.len());
    let mut weight_sum = 0.0;
    for receiver in &place.receivers {
        weight_sum += receiver.weight;
        cumulative_weights.push(weight_sum);
    }
    let pick_wall = |unit: f64| -> usize {
        cumulative_weights
            .partition_point(|&w| w <= unit * weight_sum)
            .min(place.receivers.len() - 1)
    };

    let mut cache: HashMap<(usize, usize), Option<(Candidate, Received)>> = HashMap::new();
    let mut certain_step = if quiet {
        QUIET_CERTAIN_STEP
    } else {
        AUDIBLE_CERTAIN_STEP
    };
    let mut draw_count = if quiet {
        QUIET_INITIAL_DRAWS
    } else {
        AUDIBLE_INITIAL_DRAWS
    };
    let mut max_draws = if quiet {
        QUIET_MAX_DRAWS
    } else {
        AUDIBLE_MAX_DRAWS
    };
    let mut round_index = 0u64;

    loop {
        round_index += 1;
        let mut promoted: Vec<PairCand> = Vec::with_capacity(certain_step);
        for _ in 0..certain_step {
            let Some(pair) = queue.pop() else {
                break;
            };
            promoted.push(pair);
        }
        let mut needed: BTreeSet<(usize, usize)> = BTreeSet::new();
        for pair in &promoted {
            if !cache.contains_key(&(pair.piece, pair.rx)) {
                needed.insert((pair.piece, pair.rx));
            }
        }
        if !needed.is_empty() {
            let todo: Vec<(usize, usize)> = needed.into_iter().collect();
            let evals: Vec<Result<Option<(Candidate, Received)>, String>> = todo
                .par_iter()
                .map_init(Scratch::default, |scratch, &(piece, rx)| {
                    eval_pair(&receivers[rx], &queue.pieces[piece], attributes, scratch)
                })
                .collect();
            for ((piece, rx), result) in todo.into_iter().zip(evals) {
                layer.evaluated_pairs += 1;
                cache.insert((piece, rx), result?);
            }
        }
        for pair in promoted {
            if let Some((local, received)) =
                cache.get(&(pair.piece, pair.rx)).and_then(Option::as_ref)
            {
                layer.receivers[pair.rx].add(local, received);
            } else {
                layer.receivers[pair.rx].covered += 1;
            }
        }

        if queue.is_empty() {
            return Ok(());
        }
        let current_mean = layer.mean_energy(place);
        let remaining = queue.remaining_bound();
        if (0..PERIODS).all(|period| {
            remaining[period] + layer.omitted_carry[period] <= omitted_frac * current_mean[period]
        }) {
            for (carry, val) in layer.omitted_carry.iter_mut().zip(remaining) {
                *carry += val;
            }
            return Ok(());
        }

        let heap_slice = queue.heap.as_slice();
        let mut heap_prefix = Vec::with_capacity(heap_slice.len() + 1);
        heap_prefix.push(0.0);
        for pair in heap_slice {
            heap_prefix.push(*heap_prefix.last().unwrap() + pair.order.max(0.0));
        }
        let heap_weight = *heap_prefix.last().unwrap();
        let unexpanded_weight = unexpanded_prefix[queue.unexpanded_len];
        let total_weight = heap_weight + unexpanded_weight;
        if total_weight <= 0.0 || !total_weight.is_finite() {
            return Ok(());
        }

        let mut rng = SplitMix(seed ^ round_index.wrapping_mul(0x517c_c1b7_2722_0a95));
        let mut draws: Vec<(usize, usize, bool, f64)> = Vec::with_capacity(draw_count);
        let mut needed_draws: BTreeSet<(usize, usize)> = BTreeSet::new();
        for _ in 0..draw_count {
            let target = rng.unit() * total_weight;
            if target < heap_weight && !heap_slice.is_empty() {
                let idx = heap_prefix
                    .partition_point(|&v| v <= target)
                    .saturating_sub(1)
                    .min(heap_slice.len() - 1);
                let pair = &heap_slice[idx];
                if !cache.contains_key(&(pair.piece, pair.rx)) {
                    needed_draws.insert((pair.piece, pair.rx));
                }
                draws.push((pair.piece, pair.rx, true, pair.order));
            } else if queue.unexpanded_len > 0 {
                let piece_target = (target - heap_weight).clamp(0.0, unexpanded_weight);
                let piece = unexpanded_prefix[..=queue.unexpanded_len]
                    .partition_point(|&v| v <= piece_target)
                    .saturating_sub(1)
                    .min(queue.unexpanded_len - 1);
                let rx = pick_wall(rng.unit());
                if !cache.contains_key(&(piece, rx)) {
                    needed_draws.insert((piece, rx));
                }
                draws.push((piece, rx, false, queue.pieces[piece].order));
            }
        }
        if !needed_draws.is_empty() {
            let todo: Vec<(usize, usize)> = needed_draws.into_iter().collect();
            let evals: Vec<Result<Option<(Candidate, Received)>, String>> = todo
                .par_iter()
                .map_init(Scratch::default, |scratch, &(piece, rx)| {
                    eval_pair(&receivers[rx], &queue.pieces[piece], attributes, scratch)
                })
                .collect();
            for ((piece, rx), result) in todo.into_iter().zip(evals) {
                layer.evaluated_pairs += 1;
                cache.insert((piece, rx), result?);
            }
        }

        let mut mean = [0.0; PERIODS];
        let mut square = [0.0; PERIODS];
        let draw_count_f = draws.len().max(1) as f64;
        for &(piece, rx, is_pair, item_order) in &draws {
            let Some((_, received)) = cache.get(&(piece, rx)).and_then(Option::as_ref) else {
                continue;
            };
            let energies = period_sums(&received.bands);
            let scale = if is_pair {
                place.receivers[rx].weight * total_weight / item_order
            } else {
                total_weight / item_order
            };
            for period in 0..PERIODS {
                let value = energies[period] * scale;
                mean[period] += value / draw_count_f;
                square[period] += value * value / draw_count_f;
            }
        }
        let variance: [f64; PERIODS] = if draws.len() <= 1 {
            [0.0; PERIODS]
        } else {
            std::array::from_fn(|period| {
                (square[period] - mean[period] * mean[period]).max(0.0) / (draw_count_f - 1.0)
            })
        };
        let answer: [f64; PERIODS] =
            std::array::from_fn(|period| current_mean[period] + mean[period]);
        if !quiet {
            let upper_bound: [f64; PERIODS] = std::array::from_fn(|period| {
                let cumulative_var = layer.mean_variance[period] + variance[period];
                answer[period] + 2.0 * cumulative_var.sqrt()
            });
            if lden_energy(&upper_bound) < QUIET_LAYER_RATIO * known_total_lden {
                quiet = true;
                tol = QUIET_TOLERANCE;
                omitted_frac = QUIET_OMITTED_FRACTION;
                certain_step = QUIET_CERTAIN_STEP;
                max_draws = QUIET_MAX_DRAWS;
            }
        }
        let converged = cumulative_converged(layer.mean_variance, variance, answer, tol);
        if converged || draw_count >= max_draws {
            if !converged {
                record_cap_uncertainty(
                    &mut layer.omitted_carry,
                    layer.mean_variance,
                    variance,
                    mean,
                    answer,
                    remaining,
                    tol,
                );
            }
            for period in 0..PERIODS {
                layer.mean_estimate[period] += mean[period];
                layer.mean_variance[period] += variance[period];
            }
            for &(piece, rx, is_pair, item_order) in &draws {
                let Some((_, received)) = cache.get(&(piece, rx)).and_then(Option::as_ref) else {
                    continue;
                };
                let weight = if is_pair {
                    place.receivers[rx].weight * total_weight / (draw_count_f * item_order)
                } else {
                    total_weight / (draw_count_f * item_order)
                };
                for (dst, src) in layer.mean_spectrum.iter_mut().zip(received.bands) {
                    for (sum, val) in dst.iter_mut().zip(src) {
                        *sum += val * weight;
                    }
                }
            }
            return Ok(());
        }
        draw_count = (draw_count * 2).min(max_draws);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Defect 8: stopping must decide on cumulative variance across all rings so far, and hitting
    /// the draw cap without convergence must record the unproved tail into `omitted_carry`.
    #[test]
    fn cumulative_variance_stop_and_draw_cap_uncertainty() {
        let answer = [100.0; PERIODS];
        let tol = 0.05;
        // Each ring alone has 2*SE = 4.0 <= 5.0 (0.05 * 100), but together 2*sqrt(4 + 4) = 5.66 > 5.0.
        let prior_var = [4.0; PERIODS];
        let current_var = [4.0; PERIODS];
        assert!(cumulative_converged(
            [0.0; PERIODS],
            current_var,
            answer,
            tol
        ));
        assert!(
            !cumulative_converged(prior_var, current_var, answer, tol),
            "cumulative variance across rings exceeds tolerance"
        );

        let mut omitted_carry = [0.0; PERIODS];
        let mean = [10.0; PERIODS];
        let remaining_bound = [45.0; PERIODS];
        record_cap_uncertainty(
            &mut omitted_carry,
            prior_var,
            current_var,
            mean,
            answer,
            remaining_bound,
            tol,
        );
        assert!(
            (omitted_carry[0] - 35.0).abs() < 1e-12,
            "draw cap must add unproved tail bound (35.0), got {}",
            omitted_carry[0]
        );
    }
}
