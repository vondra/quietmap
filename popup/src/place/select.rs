//! Place-wide source selection over weighted receivers: single-receiver clicks run `selection::select`
//! unchanged, `--exact` evaluates every pair, and fast buildings schedule `(piece, receiver)` pairs
//! against the place mean with one lazy heap and unbiased PPS sampling (`place::sample`).

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::evaluate::{Bands, Received, Receiver, Scratch, received_bands};
use crate::place::Place;
use crate::place::sample::sample_place_rest;
use crate::sampling::SAMPLING_TOLERANCE;
use crate::selection::{
    LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION, evaluation_order, select,
};
use physics::bands::{BANDS, PERIODS, lden_energy};
use physics::bound::{ReceiverBound, Spread, received_energy_bound, receiver_bound};
use rayon::prelude::*;
use std::collections::BinaryHeap;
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

/// A layer whose energy sits more than ~11 dB below the known place total cannot move the total by
/// more than 0.03 dB and only needs <= 1 dB layer accuracy (`tol = 0.045`, ~0.19 dB 2-SE).
pub(crate) const QUIET_LAYER_RATIO: f64 = 0.08;
pub(crate) const QUIET_TOLERANCE: f64 = 0.045;
pub(crate) const QUIET_OMITTED_FRACTION: f64 = 0.04;
const AUDIBLE_PROVEN_LIMIT: usize = 2_048;
const QUIET_EARLY_SAMPLE_LIMIT: usize = 256;

/// One layer's selection state across all receivers of a place.
pub(crate) struct PlaceLayer {
    pub layer: Layer,
    pub receivers: Vec<LayerSelection>,
    pub pending: Vec<Candidate>,
    /// Multi-ring candidate list retained for multi-receiver complete-wall refinement.
    pub retained: Vec<Candidate>,
    /// Place-level sampled rest energy, variance and spectrum (used when `receivers.len() > 1`).
    pub mean_estimate: [f64; PERIODS],
    pub mean_variance: [f64; PERIODS],
    pub mean_spectrum: Bands,
    /// Conservative omitted energy bound carried from earlier rings.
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
            mean_estimate: [0.0; PERIODS],
            mean_variance: [0.0; PERIODS],
            mean_spectrum: [[0.0; BANDS]; PERIODS],
            omitted_carry: [0.0; PERIODS],
            candidates_seen: 0,
            evaluated_pairs: 0,
        }
    }

    pub fn mean_energy(&self, place: &Place) -> [f64; PERIODS] {
        if place.is_single() {
            return self.receivers[0].answer_energy();
        }
        let mut out = self.mean_estimate;
        for (rx, sel) in self.receivers.iter().enumerate() {
            let w = place.receivers[rx].weight;
            let ans = sel.answer_energy();
            for (sum, val) in out.iter_mut().zip(ans) {
                *sum += w * val;
            }
        }
        out
    }

    pub fn mean_uncertainty(&self, place: &Place) -> [f64; PERIODS] {
        if place.is_single() {
            return self.receivers[0].uncertainty();
        }
        let mut out = self.omitted_carry;
        for (sum, var) in out.iter_mut().zip(self.mean_variance) {
            *sum += 2.0 * var.sqrt();
        }
        out
    }
}

pub(crate) fn candidate_spread(c: &Candidate) -> Spread {
    if c.line {
        let dx = c.ends_m[1][0] - c.ends_m[0][0];
        let dy = c.ends_m[1][1] - c.ends_m[0][1];
        Spread::Line {
            length_m: dx.hypot(dy),
        }
    } else {
        Spread::Point
    }
}

/// Evaluates one `(rx, candidate)` pair at `receiver.position`.
pub(crate) fn eval_pair(
    receiver: &Receiver<'_, '_>,
    candidate: &Candidate,
    attributes: &Attributes,
    scratch: &mut Scratch,
) -> Result<Option<(Candidate, Received)>, String> {
    let dist = candidate.distance_from(receiver.position);
    if dist > GROUND_REACH_M {
        return Ok(None);
    }
    let mut local = candidate.clone();
    local.distance_m = dist;
    let received = received_bands(receiver, &local, &attributes[local.attribute], scratch)?;
    Ok(Some((local, received)))
}

#[derive(Clone)]
pub(crate) struct PairCand {
    pub piece: usize,
    pub rx: usize,
    pub w_bound: [f64; PERIODS],
    pub order: f64,
}

impl PartialEq for PairCand {
    fn eq(&self, other: &Self) -> bool {
        self.order.to_bits() == other.order.to_bits()
            && self.piece == other.piece
            && self.rx == other.rx
    }
}
impl Eq for PairCand {}
impl PartialOrd for PairCand {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for PairCand {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order
            .total_cmp(&other.order)
            .then(other.piece.cmp(&self.piece))
            .then(other.rx.cmp(&self.rx))
    }
}

/// Lazy max-queue of `(piece, rx)` pairs over `pieces` sorted ascending by `order`.
pub(crate) struct LazyPairQueue<'a> {
    pub pieces: &'a [Candidate],
    pub unexpanded_len: usize,
    unexpanded_bound: [f64; PERIODS],
    pub heap: BinaryHeap<PairCand>,
    expanded_bound: [f64; PERIODS],
    rx_bounds: &'a [ReceiverBound],
    place: &'a Place,
    attributes: &'a Attributes,
    max_w: f64,
}

impl<'a> LazyPairQueue<'a> {
    fn new(
        pieces: &'a [Candidate],
        rx_bounds: &'a [ReceiverBound],
        place: &'a Place,
        attributes: &'a Attributes,
        max_w: f64,
    ) -> Self {
        let mut unexpanded_bound = [0.0; PERIODS];
        for c in pieces {
            for (sum, val) in unexpanded_bound.iter_mut().zip(c.bound) {
                *sum += val;
            }
        }
        Self {
            pieces,
            unexpanded_len: pieces.len(),
            unexpanded_bound,
            heap: BinaryHeap::new(),
            expanded_bound: [0.0; PERIODS],
            rx_bounds,
            place,
            attributes,
            max_w,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.heap.is_empty() && self.unexpanded_len == 0
    }

    pub fn remaining_bound(&self) -> [f64; PERIODS] {
        std::array::from_fn(|p| self.expanded_bound[p] + self.unexpanded_bound[p])
    }

    fn expand_one(&mut self) {
        self.unexpanded_len -= 1;
        let pi = self.unexpanded_len;
        let c = &self.pieces[pi];
        for (sum, val) in self.unexpanded_bound.iter_mut().zip(c.bound) {
            *sum = (*sum - val).max(0.0);
        }
        let attr = &self.attributes[c.attribute];
        let spread = candidate_spread(c);
        for (rx, (pr, rb)) in self.place.receivers.iter().zip(self.rx_bounds).enumerate() {
            let d = c.distance_from(pr.position);
            if d > GROUND_REACH_M {
                continue;
            }
            let raw = received_energy_bound(&attr.energy, spread, d, rb);
            let w_bound: [f64; PERIODS] = std::array::from_fn(|p| pr.weight * raw[p]);
            for (sum, val) in self.expanded_bound.iter_mut().zip(w_bound) {
                *sum += val;
            }
            self.heap.push(PairCand {
                piece: pi,
                rx,
                w_bound,
                order: lden_energy(&w_bound),
            });
        }
    }

    pub fn pop(&mut self) -> Option<PairCand> {
        while self.unexpanded_len > 0 {
            let top_piece_ceil = self.max_w * self.pieces[self.unexpanded_len - 1].order;
            if self.heap.peek().is_some_and(|p| p.order >= top_piece_ceil) {
                break;
            }
            self.expand_one();
        }
        let pair = self.heap.pop()?;
        for (sum, val) in self.expanded_bound.iter_mut().zip(pair.w_bound) {
            *sum = (*sum - val).max(0.0);
        }
        Some(pair)
    }

    fn push_back(&mut self, pair: PairCand) {
        for (sum, val) in self.expanded_bound.iter_mut().zip(pair.w_bound) {
            *sum += val;
        }
        self.heap.push(pair);
    }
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
    if place.is_single() {
        let mut single: Vec<LayerSelection> = layers
            .iter_mut()
            .map(|l| {
                let mut sel = std::mem::replace(&mut l.receivers[0], LayerSelection::new(l.layer));
                sel.pending.append(&mut l.pending);
                sel
            })
            .collect();
        let res = select(&mut single, &receivers[0], attributes, exact, seed);
        for (layer, sel) in layers.iter_mut().zip(single) {
            layer.evaluated_pairs = sel.evaluated;
            layer.receivers[0] = sel;
        }
        return res;
    }

    let count = receivers.len();
    if exact {
        for layer in layers.iter_mut() {
            let pending = std::mem::take(&mut layer.pending);
            if pending.is_empty() {
                continue;
            }
            let tasks: Vec<(usize, usize)> = (0..pending.len())
                .flat_map(|ci| (0..count).map(move |rx| (ci, rx)))
                .collect();
            let evals: Vec<Result<Option<(Candidate, Received)>, String>> = tasks
                .par_iter()
                .map_init(Scratch::default, |scratch, &(ci, rx)| {
                    eval_pair(&receivers[rx], &pending[ci], attributes, scratch)
                })
                .collect();
            for ((_, rx), res) in tasks.into_iter().zip(evals) {
                layer.evaluated_pairs += 1;
                if let Some((local, received)) = res? {
                    layer.receivers[rx].add(&local, &received);
                } else {
                    layer.receivers[rx].covered += 1;
                }
            }
        }
        return Ok(());
    }

    let rx_bounds: Vec<ReceiverBound> = place
        .receivers
        .iter()
        .map(|r| {
            receiver_bound(
                place.weather.favourable.maximum(),
                r.reflection_db,
                place.weather.alpha_db_per_km,
            )
        })
        .collect();
    let max_w = place
        .receivers
        .iter()
        .map(|r| r.weight)
        .fold(0.0f64, f64::max);

    let mut place_total_known = [0.0; PERIODS];
    for layer in layers.iter() {
        let e = layer.mean_energy(place);
        for (sum, val) in place_total_known.iter_mut().zip(e) {
            *sum += val;
        }
    }

    for layer_kind in LAYER_EVAL_ORDER {
        let li = layer_kind as usize;
        let layer = &mut layers[li];
        let mut pieces = std::mem::take(&mut layer.pending);
        if pieces.is_empty() {
            continue;
        }
        let prev_layer_e = layer.mean_energy(place);
        pieces.par_sort_unstable_by(evaluation_order);
        layer.retained.extend(pieces.iter().cloned());

        let mut queue = LazyPairQueue::new(&pieces, &rx_bounds, place, attributes, max_w);
        let rem0 = queue.remaining_bound();
        let ceil_e: [f64; PERIODS] = std::array::from_fn(|p| prev_layer_e[p] + rem0[p]);
        let known_total_lden = lden_energy(&place_total_known);
        let quiet = lden_energy(&ceil_e) < QUIET_LAYER_RATIO * known_total_lden;
        let proven_limit = if quiet {
            QUIET_EARLY_SAMPLE_LIMIT
        } else {
            AUDIBLE_PROVEN_LIMIT
        };
        let omitted_frac = if quiet {
            QUIET_OMITTED_FRACTION
        } else {
            OMITTED_ENERGY_FRACTION
        };
        let tol = if quiet {
            QUIET_TOLERANCE
        } else {
            SAMPLING_TOLERANCE
        };

        let mut taken = 0usize;
        let mut sampled = false;
        loop {
            let mean_ans = layer.mean_energy(place);
            let rem = queue.remaining_bound();
            let omitted: [f64; PERIODS] = std::array::from_fn(|p| rem[p] + layer.omitted_carry[p]);
            if (0..PERIODS).all(|p| omitted[p] <= omitted_frac * mean_ans[p]) {
                for (carry, val) in layer.omitted_carry.iter_mut().zip(rem) {
                    *carry += val;
                }
                break;
            }
            if queue.is_empty() {
                break;
            }
            if taken >= QUIET_EARLY_SAMPLE_LIMIT && lden_energy(&mean_ans) < 0.02 * known_total_lden
            {
                sampled = true;
                break;
            }
            let mut batch: Vec<PairCand> = Vec::with_capacity(MINIMUM_BATCH);
            let mut sim_rem = omitted;
            let mut sim_eval = mean_ans;
            while batch.len() < MINIMUM_BATCH
                || !(0..PERIODS).all(|p| sim_rem[p] <= omitted_frac * sim_eval[p])
            {
                let Some(pair) = queue.pop() else {
                    break;
                };
                for (r, (ev, val)) in sim_rem
                    .iter_mut()
                    .zip(sim_eval.iter_mut().zip(pair.w_bound))
                {
                    *r = (*r - val).max(0.0);
                    *ev += val;
                }
                batch.push(pair);
                if taken + batch.len() > proven_limit {
                    for p in batch.drain(..) {
                        queue.push_back(p);
                    }
                    sampled = true;
                    break;
                }
            }
            if sampled || batch.is_empty() {
                break;
            }
            let evals: Vec<Result<Option<(Candidate, Received)>, String>> = batch
                .par_iter()
                .map_init(Scratch::default, |scratch, p| {
                    eval_pair(&receivers[p.rx], &pieces[p.piece], attributes, scratch)
                })
                .collect();
            for (p, res) in batch.into_iter().zip(evals) {
                layer.evaluated_pairs += 1;
                taken += 1;
                if let Some((local, received)) = res? {
                    layer.receivers[p.rx].add(&local, &received);
                } else {
                    layer.receivers[p.rx].covered += 1;
                }
            }
        }

        if sampled && !queue.is_empty() {
            sample_place_rest(
                layer,
                &mut queue,
                place,
                receivers,
                attributes,
                quiet,
                tol,
                omitted_frac,
                known_total_lden,
                seed ^ (li as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
            )?;
        }

        let new_layer_e = layer.mean_energy(place);
        for p in 0..PERIODS {
            place_total_known[p] += (new_layer_e[p] - prev_layer_e[p]).max(0.0);
        }
    }
    Ok(())
}
