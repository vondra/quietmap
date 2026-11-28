//! Unbiased PPS sampling over the remaining `(piece, receiver)` pairs and unexpanded pieces of
//! one layer after the deterministic lazy-heap prefix in `place::select`.

use crate::candidates::{Attributes, Candidate};
use crate::evaluate::{Received, Receiver, Scratch, period_sums};
use crate::place::Place;
use crate::place::select::{
    LazyPairQueue, PairCand, PlaceLayer, QUIET_LAYER_RATIO, QUIET_OMITTED_FRACTION,
    QUIET_TOLERANCE, eval_pair,
};
use crate::selection::SplitMix;
use physics::bands::{PERIODS, lden_energy};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};

/// Evaluates individual certain pairs from `queue` and takes PPS draws from remaining heap pairs
/// and unexpanded pieces (one wall per unexpanded draw, zero bulk `M`-wall expansion) until the
/// unbiased Hansen-Hurwitz 2*SE falls within `tol`.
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
    let mut unexp_prefix = Vec::with_capacity(queue.unexpanded_len + 1);
    unexp_prefix.push(0.0);
    for c in &queue.pieces[..queue.unexpanded_len] {
        unexp_prefix.push(*unexp_prefix.last().unwrap() + c.order.max(0.0));
    }
    let mut cum_w = Vec::with_capacity(place.receivers.len());
    let mut acc_w = 0.0;
    for r in &place.receivers {
        acc_w += r.weight;
        cum_w.push(acc_w);
    }
    let pick_wall = |u: f64| -> usize {
        cum_w
            .partition_point(|&w| w <= u * acc_w)
            .min(place.receivers.len() - 1)
    };

    let mut cache: HashMap<(usize, usize), Option<(Candidate, Received)>> = HashMap::new();
    let mut certain_step = if quiet { 32 } else { 256 };
    let mut n_draws = if quiet { 128usize } else { 256usize };
    let mut max_draws = if quiet { 2_048usize } else { 4_096usize };
    let mut round_idx = 0u64;

    loop {
        round_idx += 1;
        let mut promoted: Vec<PairCand> = Vec::with_capacity(certain_step);
        for _ in 0..certain_step {
            let Some(pair) = queue.pop() else {
                break;
            };
            promoted.push(pair);
        }
        let mut needed: BTreeSet<(usize, usize)> = BTreeSet::new();
        for p in &promoted {
            if !cache.contains_key(&(p.piece, p.rx)) {
                needed.insert((p.piece, p.rx));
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
            for ((piece, rx), res) in todo.into_iter().zip(evals) {
                layer.evaluated_pairs += 1;
                cache.insert((piece, rx), res?);
            }
        }
        for p in promoted {
            if let Some((local, received)) = cache.get(&(p.piece, p.rx)).and_then(Option::as_ref) {
                layer.receivers[p.rx].add(local, received);
            } else {
                layer.receivers[p.rx].covered += 1;
            }
        }

        if queue.is_empty() {
            return Ok(());
        }
        let cur_mean = layer.mean_energy(place);
        let rem = queue.remaining_bound();
        if (0..PERIODS).all(|p| rem[p] + layer.omitted_carry[p] <= omitted_frac * cur_mean[p]) {
            for (carry, val) in layer.omitted_carry.iter_mut().zip(rem) {
                *carry += val;
            }
            return Ok(());
        }

        let heap_slice = queue.heap.as_slice();
        let mut heap_prefix = Vec::with_capacity(heap_slice.len() + 1);
        heap_prefix.push(0.0);
        for p in heap_slice {
            heap_prefix.push(*heap_prefix.last().unwrap() + p.order.max(0.0));
        }
        let w_heap = *heap_prefix.last().unwrap();
        let w_unexp = unexp_prefix[queue.unexpanded_len];
        let w_tot = w_heap + w_unexp;
        if w_tot <= 0.0 || !w_tot.is_finite() {
            return Ok(());
        }

        let mut rng = SplitMix(seed ^ round_idx.wrapping_mul(0x517c_c1b7_2722_0a95));
        let mut draws: Vec<(usize, usize, bool, f64)> = Vec::with_capacity(n_draws);
        let mut needed_draws: BTreeSet<(usize, usize)> = BTreeSet::new();
        for _ in 0..n_draws {
            let u = rng.unit() * w_tot;
            if u < w_heap && !heap_slice.is_empty() {
                let idx = heap_prefix
                    .partition_point(|&v| v <= u)
                    .saturating_sub(1)
                    .min(heap_slice.len() - 1);
                let p = &heap_slice[idx];
                if !cache.contains_key(&(p.piece, p.rx)) {
                    needed_draws.insert((p.piece, p.rx));
                }
                draws.push((p.piece, p.rx, true, p.order));
            } else if queue.unexpanded_len > 0 {
                let u_piece = (u - w_heap).clamp(0.0, w_unexp);
                let pi = unexp_prefix[..=queue.unexpanded_len]
                    .partition_point(|&v| v <= u_piece)
                    .saturating_sub(1)
                    .min(queue.unexpanded_len - 1);
                let rx = pick_wall(rng.unit());
                if !cache.contains_key(&(pi, rx)) {
                    needed_draws.insert((pi, rx));
                }
                draws.push((pi, rx, false, queue.pieces[pi].order));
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
            for ((piece, rx), res) in todo.into_iter().zip(evals) {
                layer.evaluated_pairs += 1;
                cache.insert((piece, rx), res?);
            }
        }

        let mut mean = [0.0; PERIODS];
        let mut square = [0.0; PERIODS];
        let n_f = draws.len().max(1) as f64;
        for &(piece, rx, is_pair, item_order) in &draws {
            let Some((_, received)) = cache.get(&(piece, rx)).and_then(Option::as_ref) else {
                continue;
            };
            let e = period_sums(&received.bands);
            let scale = if is_pair {
                place.receivers[rx].weight * w_tot / item_order
            } else {
                w_tot / item_order
            };
            for p in 0..PERIODS {
                let v = e[p] * scale;
                mean[p] += v / n_f;
                square[p] += v * v / n_f;
            }
        }
        let variance: [f64; PERIODS] = if draws.len() <= 1 {
            [0.0; PERIODS]
        } else {
            std::array::from_fn(|p| (square[p] - mean[p] * mean[p]).max(0.0) / (n_f - 1.0))
        };
        let answer: [f64; PERIODS] = std::array::from_fn(|p| cur_mean[p] + mean[p]);
        if !quiet {
            let ucb: [f64; PERIODS] = std::array::from_fn(|p| answer[p] + 2.0 * variance[p].sqrt());
            if lden_energy(&ucb) < QUIET_LAYER_RATIO * known_total_lden {
                quiet = true;
                tol = QUIET_TOLERANCE;
                omitted_frac = QUIET_OMITTED_FRACTION;
                certain_step = 32;
                max_draws = 2_048;
            }
        }
        let converged = (0..PERIODS).all(|p| 2.0 * variance[p].sqrt() <= tol * answer[p]);
        if converged || n_draws >= max_draws {
            for p in 0..PERIODS {
                layer.mean_estimate[p] += mean[p];
                layer.mean_variance[p] += variance[p];
            }
            for &(piece, rx, is_pair, item_order) in &draws {
                let Some((_, received)) = cache.get(&(piece, rx)).and_then(Option::as_ref) else {
                    continue;
                };
                let weight = if is_pair {
                    place.receivers[rx].weight * w_tot / (n_f * item_order)
                } else {
                    w_tot / (n_f * item_order)
                };
                for (dst, src) in layer.mean_spectrum.iter_mut().zip(received.bands) {
                    for (s, v) in dst.iter_mut().zip(src) {
                        *s += v * weight;
                    }
                }
            }
            return Ok(());
        }
        n_draws = (n_draws * 2).min(max_draws);
    }
}
