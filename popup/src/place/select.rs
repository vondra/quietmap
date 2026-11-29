//! Place-wide source selection over weighted receivers: outdoor clicks run `selection::select`
//! unchanged, `--exact` evaluates every pair in bounded batches, and fast buildings schedule
//! `(piece, receiver)` pairs against the place mean with one lazy heap and unbiased PPS sampling.

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Bands, Received, Receiver, Scratch, received_bands};
use crate::place::Place;
use crate::place::queue::{LazyPairQueue, PairCand};
use crate::place::sample::sample_place_rest;
use crate::sampling::SAMPLING_TOLERANCE;
use crate::selection::{
    LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION, PROVEN_ROUND_LIMIT, evaluation_order,
    select,
};
use physics::bands::{BANDS, PERIODS, lden_energy};
use physics::bound::{ReceiverBound, receiver_bound};
use rayon::prelude::*;
use std::collections::HashMap;
use tiles::sources::Layer;

/// Layer evaluation order: loudest dominant layers first so quiet layers (> 11 dB below total)
/// know the place total before selecting or sampling.
pub(crate) const LAYER_EVAL_ORDER: [Layer; 6] = [
    Layer::Road,
    Layer::Building,
    Layer::Railway,
    Layer::Industry,
    Layer::Ship,
    Layer::Aircraft,
];

/// A layer below -11 dB of known total cannot move headline Lden by more than 0.33 dB (487-building study).
pub(crate) const QUIET_LAYER_RATIO: f64 = 0.08;
/// Quiet-layer 2*SE tolerance (~0.19 dB), keeping quiet layers well inside the 1 dB bar.
pub(crate) const QUIET_TOLERANCE: f64 = 0.045;
/// Quiet-layer omitted-bound fraction (~0.17 dB), matching `QUIET_TOLERANCE`.
pub(crate) const QUIET_OMITTED_FRACTION: f64 = 0.04;
/// Multi-receiver proven prefix limit (twice single-point `PROVEN_ROUND_LIMIT`): avoids dropping
/// moderate-size urban buildings from ~1,500 deterministic pairs into 4,096-draw PPS rounds.
const PLACE_PROVEN_LIMIT: usize = 2 * PROVEN_ROUND_LIMIT;
/// Early switch to sampling for layers whose screened energy stays below -17 dB of total after
/// `PROVEN_ROUND_LIMIT / 4` proved pairs (measured on screened urban railways whose unscreened
/// ceiling exceeded -11 dB).
const QUIET_EARLY_SAMPLE_LIMIT: usize = PROVEN_ROUND_LIMIT / 4;
const QUIET_EARLY_RATIO: f64 = 0.02;
/// Bounded `(piece, receiver)` batch size for `--exact` and `--source` (~2 MB peak per batch).
pub(crate) const PAIR_BATCH: usize = 4 * PROVEN_ROUND_LIMIT;

/// One layer's selection state across all receivers of a place.
pub(crate) struct PlaceLayer {
    pub layer: Layer,
    pub receivers: Vec<LayerSelection>,
    pub pending: Vec<Candidate>,
    /// Multi-ring candidate list retained for multi-receiver complete-wall refinement.
    pub retained: Vec<Candidate>,
    /// Cached `(retained_index -> Received)` evaluations per receiver from place selection so
    /// pilot and complete-wall passes reuse already-traced rays without re-running physics.
    pub pair_cache: Vec<HashMap<usize, Received>>,
    /// Place-level sampled rest energy, ground variance and spectrum (used on multi-receiver buildings).
    pub mean_estimate: [f64; PERIODS],
    pub mean_variance: [f64; PERIODS],
    /// Second moment of the unpromoted one-wall aircraft boxes' samples (kept out of ground
    /// sampling).
    pub flight_variance: [f64; PERIODS],
    pub mean_spectrum: Bands,
    /// Conservative omitted energy bound carried from earlier rings or draw-capped samples.
    pub omitted_carry: [f64; PERIODS],
    pub candidates_seen: usize,
    pub evaluated_pairs: usize,
}

impl PlaceLayer {
    pub fn new(layer: Layer, count: usize) -> Self {
        Self {
            layer,
            receivers: (0..count).map(|_| LayerSelection::new(layer)).collect(),
            pending: Vec::new(),
            retained: Vec::new(),
            pair_cache: (0..count).map(|_| HashMap::new()).collect(),
            mean_estimate: [0.0; PERIODS],
            mean_variance: [0.0; PERIODS],
            flight_variance: [0.0; PERIODS],
            mean_spectrum: [[0.0; BANDS]; PERIODS],
            omitted_carry: [0.0; PERIODS],
            candidates_seen: 0,
            evaluated_pairs: 0,
        }
    }

    pub fn mean_energy(&self, place: &Place) -> [f64; PERIODS] {
        if place.is_outdoor() {
            return self.receivers[0].answer_energy();
        }
        let mut out = self.mean_estimate;
        for (rx, selection) in self.receivers.iter().enumerate() {
            let weight = place.receivers[rx].weight;
            let energy = selection.answer_energy();
            for (sum, val) in out.iter_mut().zip(energy) {
                *sum += weight * val;
            }
        }
        out
    }

    /// Estimated upper-level uncertainty per period (`omitted_carry + 2 * sqrt(mean_variance +
    /// flight_variance)`): an estimate rather than a hard bound (unheard PPS samples contribute
    /// zero sample variance, so a few quiet layers can still sit slightly below the exact level).
    pub fn mean_uncertainty(&self, place: &Place) -> [f64; PERIODS] {
        if place.is_outdoor() {
            return self.receivers[0].uncertainty();
        }
        let mut out = self.omitted_carry;
        for (period, sum) in out.iter_mut().enumerate() {
            *sum += 2.0 * (self.mean_variance[period] + self.flight_variance[period]).sqrt();
        }
        out
    }
}

/// Evaluates one `(receiver, candidate)` pair at `receiver.position`.
pub(crate) fn eval_pair(
    receiver: &Receiver<'_, '_>,
    candidate: &Candidate,
    attributes: &Attributes,
    scratch: &mut Scratch,
) -> Result<Option<(Candidate, Received)>, String> {
    let distance = candidate.distance_from(receiver.position);
    if distance > GROUND_REACH_M {
        return Ok(None);
    }
    let mut local = candidate.clone();
    local.distance_m = distance;
    let received = received_bands(receiver, &local, &attributes[local.attribute], scratch)?;
    Ok(Some((local, received)))
}

/// Selects ground sources for every layer of `place`.
pub(crate) fn select_place(
    layers: &mut [PlaceLayer],
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    attributes: &Attributes,
    exact: bool,
    seed: u64,
) -> Result<(), String> {
    if place.is_outdoor() {
        let mut single: Vec<LayerSelection> = layers
            .iter_mut()
            .map(|layer| {
                let mut selection =
                    std::mem::replace(&mut layer.receivers[0], LayerSelection::new(layer.layer));
                selection.pending.append(&mut layer.pending);
                selection
            })
            .collect();
        let result = select(&mut single, &receivers[0], attributes, exact, seed);
        for (layer, selection) in layers.iter_mut().zip(single) {
            layer.evaluated_pairs = selection.evaluated;
            layer.receivers[0] = selection;
        }
        return result;
    }

    if exact {
        return select_exact_all_pairs(layers, receivers, attributes);
    }

    let receiver_bounds: Vec<ReceiverBound> = place
        .receivers
        .iter()
        .map(|receiver| {
            receiver_bound(
                place.weather.favourable.maximum(),
                receiver.reflection_db,
                place.weather.alpha_db_per_km,
            )
        })
        .collect();
    let max_weight = place
        .receivers
        .iter()
        .map(|receiver| receiver.weight)
        .fold(0.0f64, f64::max);

    let mut place_total_known = [0.0; PERIODS];
    for layer in layers.iter() {
        let energy = layer.mean_energy(place);
        for (sum, val) in place_total_known.iter_mut().zip(energy) {
            *sum += val;
        }
    }

    for layer_kind in LAYER_EVAL_ORDER {
        let layer_index = layer_kind as usize;
        let layer = &mut layers[layer_index];
        let mut pieces = std::mem::take(&mut layer.pending);
        if pieces.is_empty() {
            continue;
        }
        let previous_energy = layer.mean_energy(place);
        pieces.par_sort_unstable_by(evaluation_order);
        let mut retained = std::mem::take(&mut layer.retained);
        let retained_base = retained.len();
        retained.append(&mut pieces);

        let mut queue = LazyPairQueue::new(
            &retained[retained_base..],
            &receiver_bounds,
            place,
            attributes,
            max_weight,
        );
        let initial_remaining = queue.remaining_bound();
        let ceiling_energy: [f64; PERIODS] =
            std::array::from_fn(|p| previous_energy[p] + initial_remaining[p]);
        let known_total_lden = lden_energy(&place_total_known);
        let quiet = lden_energy(&ceiling_energy) < QUIET_LAYER_RATIO * known_total_lden;
        let proven_limit = if quiet {
            QUIET_EARLY_SAMPLE_LIMIT
        } else {
            PLACE_PROVEN_LIMIT
        };
        let omitted_fraction = if quiet {
            QUIET_OMITTED_FRACTION
        } else {
            OMITTED_ENERGY_FRACTION
        };
        let tolerance = if quiet {
            QUIET_TOLERANCE
        } else {
            SAMPLING_TOLERANCE
        };

        let sampled_res = run_proven_prefix(
            layer,
            retained_base,
            &mut queue,
            place,
            receivers,
            attributes,
            proven_limit,
            omitted_fraction,
            known_total_lden,
        );
        let sample_res = match sampled_res {
            Ok(true) if !queue.is_empty() => sample_place_rest(
                layer,
                retained_base,
                &mut queue,
                place,
                receivers,
                attributes,
                quiet,
                tolerance,
                omitted_fraction,
                known_total_lden,
                seed ^ (layer_index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
            ),
            Ok(_) => Ok(()),
            Err(err) => Err(err),
        };
        drop(queue);
        layer.retained = retained;
        sample_res?;

        let updated_energy = layer.mean_energy(place);
        for period in 0..PERIODS {
            place_total_known[period] +=
                (updated_energy[period] - previous_energy[period]).max(0.0);
        }
    }
    Ok(())
}

/// Evaluates every `(candidate, receiver)` pair in bounded batches for `--exact`.
fn select_exact_all_pairs(
    layers: &mut [PlaceLayer],
    receivers: &[Receiver<'_, '_>],
    attributes: &Attributes,
) -> Result<(), String> {
    let count = receivers.len();
    for layer in layers.iter_mut() {
        let pending = std::mem::take(&mut layer.pending);
        if pending.is_empty() {
            continue;
        }
        let mut batch: Vec<(usize, usize)> = Vec::with_capacity(PAIR_BATCH);
        let flush = |batch: &[(usize, usize)], layer: &mut PlaceLayer| -> Result<(), String> {
            let evals: Vec<Result<Option<(Candidate, Received)>, String>> = batch
                .par_iter()
                .map_init(Scratch::default, |scratch, &(piece, rx)| {
                    eval_pair(&receivers[rx], &pending[piece], attributes, scratch)
                })
                .collect();
            for (&(_, rx), result) in batch.iter().zip(evals) {
                layer.evaluated_pairs += 1;
                if let Some((local, received)) = result? {
                    layer.receivers[rx].add(&local, &received);
                } else {
                    layer.receivers[rx].covered += 1;
                }
            }
            Ok(())
        };
        for piece in 0..pending.len() {
            for rx in 0..count {
                batch.push((piece, rx));
                if batch.len() >= PAIR_BATCH {
                    flush(&batch, layer)?;
                    batch.clear();
                }
            }
        }
        if !batch.is_empty() {
            flush(&batch, layer)?;
        }
    }
    Ok(())
}

/// Evaluates the deterministic loudest-bound prefix of `queue`; returns `true` if sampling should
/// finish the remaining tail.
#[allow(clippy::too_many_arguments)]
fn run_proven_prefix(
    layer: &mut PlaceLayer,
    retained_base: usize,
    queue: &mut LazyPairQueue<'_>,
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    attributes: &Attributes,
    proven_limit: usize,
    omitted_fraction: f64,
    known_total_lden: f64,
) -> Result<bool, String> {
    let mut taken = 0usize;
    loop {
        let mean_energy = layer.mean_energy(place);
        let remaining = queue.remaining_bound();
        let omitted: [f64; PERIODS] =
            std::array::from_fn(|p| remaining[p] + layer.omitted_carry[p]);
        if (0..PERIODS).all(|p| omitted[p] <= omitted_fraction * mean_energy[p]) {
            for (carry, val) in layer.omitted_carry.iter_mut().zip(remaining) {
                *carry += val;
            }
            return Ok(false);
        }
        if queue.is_empty() {
            return Ok(false);
        }
        if taken >= QUIET_EARLY_SAMPLE_LIMIT
            && lden_energy(&mean_energy) < QUIET_EARLY_RATIO * known_total_lden
        {
            return Ok(true);
        }
        let mut batch: Vec<PairCand> = Vec::with_capacity(MINIMUM_BATCH);
        let mut simulated_remaining = omitted;
        let mut simulated_evaluated = mean_energy;
        while batch.len() < MINIMUM_BATCH
            || !(0..PERIODS)
                .all(|p| simulated_remaining[p] <= omitted_fraction * simulated_evaluated[p])
        {
            let Some(pair) = queue.pop() else {
                break;
            };
            for (rem, (ev, val)) in simulated_remaining
                .iter_mut()
                .zip(simulated_evaluated.iter_mut().zip(pair.w_bound))
            {
                *rem = (*rem - val).max(0.0);
                *ev += val;
            }
            batch.push(pair);
            if taken + batch.len() > proven_limit {
                for pair in batch.drain(..) {
                    queue.push_back(pair);
                }
                return Ok(true);
            }
        }
        if batch.is_empty() {
            return Ok(false);
        }
        let evals: Vec<Result<Option<(Candidate, Received)>, String>> = batch
            .par_iter()
            .map_init(Scratch::default, |scratch, pair| {
                eval_pair(
                    &receivers[pair.rx],
                    &queue.pieces[pair.piece],
                    attributes,
                    scratch,
                )
            })
            .collect();
        for (pair, result) in batch.into_iter().zip(evals) {
            layer.evaluated_pairs += 1;
            taken += 1;
            if let Some((local, received)) = result? {
                layer.pair_cache[pair.rx].insert(retained_base + pair.piece, received);
                layer.receivers[pair.rx].add(&local, &received);
            } else {
                layer.receivers[pair.rx].covered += 1;
            }
        }
    }
}
