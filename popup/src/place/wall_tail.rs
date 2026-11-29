//! Hansen-Hurwitz bound-proportional wall-tail sampler for `complete_wall_selections`, reading
//! `PreparedRetained::far_tail_cumulative` directly in O(log N) with one shared cumulative total
//! for both draws and weights.

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Received, Receiver, Scratch, period_sums, received_bands};
use crate::place::complete_wall::COMPLETE_WALL_INITIAL_DRAWS;
use crate::place::walls::{NearScored, PreparedRetained};
use crate::selection::{LayerSelection, OMITTED_ENERGY_FRACTION, SplitMix};
use physics::bands::PERIODS;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};

/// One round of the split head+tail Hansen-Hurwitz sampler using the surviving cumulative table's
/// own total for both draws and weights so promoting large certainty items from the head avoids
/// losing small surviving tail totals to floating-point subtraction.
struct TailRound {
    certain: usize,
    exhaustive: bool,
    draws: Vec<usize>,
    surviving_total: f64,
}

fn plan_tail_round(
    head_orders: &[f64],
    far_tail_cum: &[f64],
    first: usize,
    size: usize,
    seed: u64,
) -> TailRound {
    let head_len = head_orders.len();
    let tail_len = far_tail_cum.len();
    let total_len = head_len + tail_len;
    let far_tail_total = far_tail_cum.last().copied().unwrap_or(0.0);

    // Compute suffix sums of `head_orders[first..]` from the right so promoting large certainty
    // items never relies on floating-point subtraction.
    let rem_head = head_len - first;
    let mut head_suffix = vec![0.0; rem_head + 1];
    for i in (0..rem_head).rev() {
        head_suffix[i] = head_suffix[i + 1] + head_orders[first + i];
    }
    let mut certain = first;
    while certain < head_len {
        let rest_order = head_suffix[certain - first] + far_tail_total;
        if head_orders[certain] * size as f64 >= rest_order {
            certain += 1;
        } else {
            break;
        }
    }

    let population = total_len - certain;
    let exhaustive = population <= size;
    if exhaustive {
        return TailRound {
            certain,
            exhaustive: true,
            draws: (certain..total_len).collect(),
            surviving_total: 0.0,
        };
    }

    let head_cum: Vec<f64> = head_orders[certain..]
        .iter()
        .scan(0.0, |sum, &ord| {
            *sum += ord;
            Some(*sum)
        })
        .collect();
    let head_sum = head_cum.last().copied().unwrap_or(0.0);
    let surviving_total = head_sum + far_tail_total;
    if surviving_total <= 0.0 {
        return TailRound {
            certain,
            exhaustive: false,
            draws: Vec::new(),
            surviving_total: 0.0,
        };
    }
    let mut random = SplitMix(seed ^ size as u64);
    let draws = (0..size)
        .map(|_| {
            let target = random.unit() * surviving_total;
            if target < head_sum && !head_cum.is_empty() {
                certain
                    + head_cum
                        .partition_point(|&s| s <= target)
                        .min(head_cum.len() - 1)
            } else if tail_len > 0 {
                let tail_target = target - head_sum;
                head_len
                    + far_tail_cum
                        .partition_point(|&s| s <= tail_target)
                        .min(tail_len - 1)
            } else {
                certain + head_cum.len().saturating_sub(1)
            }
        })
        .collect();
    TailRound {
        certain,
        exhaustive: false,
        draws,
        surviving_total,
    }
}

/// Evaluates Hansen-Hurwitz mean and variance of `round` using `round.surviving_total` (the exact
/// total of the cumulative draw table).
fn estimate_tail_round(
    round: &TailRound,
    order_of: impl Fn(usize) -> f64,
    energy_of: impl Fn(usize) -> [f64; PERIODS],
) -> ([f64; PERIODS], [f64; PERIODS]) {
    let mut estimate = [0.0; PERIODS];
    let mut square = [0.0; PERIODS];
    let count = round.draws.len() as f64;
    if round.draws.is_empty() {
        return (estimate, [0.0; PERIODS]);
    }
    for &idx in &round.draws {
        let probability = if round.exhaustive {
            1.0
        } else {
            let ord = order_of(idx);
            if ord <= 0.0 || round.surviving_total <= 0.0 {
                continue;
            }
            ord / round.surviving_total
        };
        let scale = if round.exhaustive { 1.0 } else { 1.0 / count };
        for (period, value) in energy_of(idx).into_iter().enumerate() {
            let weighted = value / probability;
            estimate[period] += weighted * scale;
            square[period] += weighted * weighted * scale;
        }
    }
    let variance = if round.exhaustive || round.draws.len() <= 1 {
        [0.0; PERIODS]
    } else {
        std::array::from_fn(|p| {
            (square[p] - estimate[p] * estimate[p]).max(0.0) * count / (count - 1.0) / count
        })
    };
    (estimate, variance)
}

/// Hansen-Hurwitz bound-proportional wall-tail sampler that merges only the small sorted head
/// (`remaining_near` + `far[far_start..far_head]`) and binary-searches `far_tail_cumulative`
/// directly in O(log N) without copying or scanning `far[far_head..]` per wall.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_wall_tail(
    selection: &mut LayerSelection,
    layer_prepared: &PreparedRetained,
    cached: Option<&HashMap<usize, Received>>,
    remaining_near: &[NearScored],
    far_start: usize,
    receiver: &Receiver<'_, '_>,
    attributes: &Attributes,
    other_energy: [f64; PERIODS],
    tolerance: f64,
    max_draws: usize,
    seed: u64,
    parallel_rays: bool,
    wall_scratch: &mut Scratch,
) -> Result<(), String> {
    let far_head = layer_prepared.far_head;
    let remaining_far_head = &layer_prepared.far[far_start.min(far_head)..far_head];
    let far_tail = &layer_prepared.far[far_head..];
    let far_tail_cum = &layer_prepared.far_tail_cumulative;

    let mut head_refs: Vec<(bool, usize)> =
        Vec::with_capacity(remaining_near.len() + remaining_far_head.len());
    let mut head_orders: Vec<f64> =
        Vec::with_capacity(remaining_near.len() + remaining_far_head.len());
    let (mut near_i, mut far_i) = (0usize, 0usize);
    while near_i < remaining_near.len() && far_i < remaining_far_head.len() {
        if remaining_near[near_i].order >= remaining_far_head[far_i].1.order {
            head_refs.push((true, near_i));
            head_orders.push(remaining_near[near_i].order);
            near_i += 1;
        } else {
            head_refs.push((false, far_i));
            head_orders.push(remaining_far_head[far_i].1.order);
            far_i += 1;
        }
    }
    while near_i < remaining_near.len() {
        head_refs.push((true, near_i));
        head_orders.push(remaining_near[near_i].order);
        near_i += 1;
    }
    while far_i < remaining_far_head.len() {
        head_refs.push((false, far_i));
        head_orders.push(remaining_far_head[far_i].1.order);
        far_i += 1;
    }

    let head_len = head_refs.len();
    let order_of = |idx: usize| -> f64 {
        if idx < head_len {
            head_orders[idx]
        } else {
            far_tail[idx - head_len].1.order
        }
    };

    type SampledWallCandidate = Option<(Candidate, [f64; PERIODS], Received)>;
    let mut evaluated: HashMap<usize, SampledWallCandidate> = HashMap::new();
    let eval_one = |scratch: &mut Scratch, idx: usize| -> Result<SampledWallCandidate, String> {
        let (retained_idx, candidate, dist) = if idx < head_len {
            let (is_near, sub_idx) = head_refs[idx];
            if is_near {
                let item = remaining_near[sub_idx];
                let (r_idx, cand) = &layer_prepared.near[item.near_index];
                (*r_idx, cand, item.distance_m)
            } else {
                let (r_idx, cand) = &remaining_far_head[sub_idx];
                (*r_idx, cand, cand.distance_from(receiver.position))
            }
        } else {
            let (r_idx, cand) = &far_tail[idx - head_len];
            (*r_idx, cand, cand.distance_from(receiver.position))
        };
        if dist <= GROUND_REACH_M {
            let mut local = candidate.clone();
            local.distance_m = dist;
            let received = match cached.and_then(|map| map.get(&retained_idx)) {
                Some(&hit) => hit,
                None => received_bands(receiver, &local, &attributes[local.attribute], scratch)?,
            };
            let energy = period_sums(&received.bands);
            Ok(Some((local, energy, received)))
        } else {
            Ok(None)
        }
    };

    let mut first = 0usize;
    let mut size = COMPLETE_WALL_INITIAL_DRAWS;
    loop {
        let round = plan_tail_round(&head_orders, far_tail_cum, first, size, seed);
        if !round.exhaustive && round.draws.is_empty() && round.certain == first {
            return Ok(());
        }
        let mut missing: Vec<usize> = (first..round.certain)
            .chain(round.draws.iter().copied())
            .filter(|idx| !evaluated.contains_key(idx))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        if !missing.is_empty() {
            if parallel_rays {
                let evals: Vec<Result<(usize, SampledWallCandidate), String>> = missing
                    .par_iter()
                    .map_init(Scratch::default, |scratch, &idx| {
                        Ok((idx, eval_one(scratch, idx)?))
                    })
                    .collect();
                for result in evals {
                    let (idx, item) = result?;
                    evaluated.insert(idx, item);
                }
            } else {
                for idx in missing {
                    let item = eval_one(wall_scratch, idx)?;
                    evaluated.insert(idx, item);
                }
            }
        }
        for idx in first..round.certain {
            if let Some((local, _, received)) = evaluated.get(&idx).and_then(Option::as_ref) {
                selection.add(local, received);
            }
        }

        let (estimate, variance) = estimate_tail_round(&round, order_of, |idx| {
            evaluated
                .get(&idx)
                .and_then(Option::as_ref)
                .map_or([0.0; PERIODS], |(_, e, _)| *e)
        });

        let wall_total: [f64; PERIODS] =
            std::array::from_fn(|p| selection.answer_energy()[p] + estimate[p] + other_energy[p]);
        let layer_total: [f64; PERIODS] =
            std::array::from_fn(|p| selection.answer_energy()[p] + estimate[p]);
        if round.exhaustive
            || round.draws.len() >= max_draws
            || (0..PERIODS).all(|p| {
                let se2 = 2.0 * variance[p].sqrt();
                se2 <= tolerance * layer_total[p] || se2 <= OMITTED_ENERGY_FRACTION * wall_total[p]
            })
        {
            for period in 0..PERIODS {
                selection.estimate[period] += estimate[period];
                selection.variance[period] += variance[period];
            }
            let count = round.draws.len() as f64;
            let mut weights: BTreeMap<usize, f64> = BTreeMap::new();
            for &idx in &round.draws {
                *weights.entry(idx).or_default() += 1.0;
            }
            for (idx, hits) in weights {
                let weight = if round.exhaustive {
                    1.0
                } else {
                    let ord = order_of(idx);
                    if ord <= 0.0 || round.surviving_total <= 0.0 {
                        continue;
                    }
                    hits / (count * ord / round.surviving_total)
                };
                if let Some((local, energy, received)) =
                    evaluated.get(&idx).and_then(Option::as_ref)
                {
                    if round.exhaustive {
                        selection.add(local, received);
                        for (est, val) in selection.estimate.iter_mut().zip(energy) {
                            *est -= val;
                        }
                    } else {
                        selection.evaluated += 1;
                        selection.add_spectrum(&received.bands.map(|per| per.map(|v| v * weight)));
                    }
                }
            }
            return Ok(());
        }
        first = round.certain;
        size *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_tail_uses_cumulative_table_total_under_extreme_dynamic_range() {
        // Head `[2^60, 511 * 1]` + unsorted tail `129 * 1`: at 2^60 one ULP is 256, so even
        // directly `(2^60 + 640) - 2^60` rounds to 512 under round-to-nearest-even (and sequential
        // addition onto 2^60 drops the 1s altogether). Using the surviving cumulative table's own
        // total must yield exact 640 with zero variance.
        let mut head_orders = vec![(1u64 << 60) as f64];
        head_orders.extend(std::iter::repeat_n(1.0, 511));
        let far_tail_cum: Vec<f64> = (1..=129).map(|k| k as f64).collect();
        let round = plan_tail_round(&head_orders, &far_tail_cum, 0, 64, 42);
        assert_eq!(round.certain, 1, "only the 2^60 head item is certain");
        assert!(!round.exhaustive);
        assert_eq!(
            round.surviving_total, 640.0,
            "surviving total must equal exact cumulative table sum 640, got {}",
            round.surviving_total
        );
        let (est, var) = estimate_tail_round(&round, |_| 1.0, |_| [1.0; PERIODS]);
        for p in 0..PERIODS {
            assert!(
                (est[p] - 640.0).abs() < 1e-9,
                "estimated tail must be 640.0, got {}",
                est[p]
            );
            assert!(
                var[p] < 1e-12,
                "equal unit contributions have zero variance, got {}",
                var[p]
            );
        }
    }
}
