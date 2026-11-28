//! Lazy per-layer max-priority queue of `(piece, receiver)` pairs sorted by weighted energy bound.

use crate::candidates::{Attributes, Candidate, GROUND_REACH_M};
use crate::place::Place;
use physics::bands::{PERIODS, lden_energy};
use physics::bound::{ReceiverBound, received_energy_bound};
use std::collections::BinaryHeap;

/// One `(piece, receiver)` candidate pair ordered by its weighted Lden energy bound.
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

/// Lazy max-queue of `(piece, receiver)` pairs over `pieces` sorted ascending by `order`.
pub(crate) struct LazyPairQueue<'a> {
    pub pieces: &'a [Candidate],
    pub unexpanded_len: usize,
    unexpanded_bound: [f64; PERIODS],
    pub heap: BinaryHeap<PairCand>,
    expanded_bound: [f64; PERIODS],
    receiver_bounds: &'a [ReceiverBound],
    place: &'a Place,
    attributes: &'a Attributes,
    max_weight: f64,
}

impl<'a> LazyPairQueue<'a> {
    pub(crate) fn new(
        pieces: &'a [Candidate],
        receiver_bounds: &'a [ReceiverBound],
        place: &'a Place,
        attributes: &'a Attributes,
        max_weight: f64,
    ) -> Self {
        let mut unexpanded_bound = [0.0; PERIODS];
        for candidate in pieces {
            for (sum, val) in unexpanded_bound.iter_mut().zip(candidate.bound) {
                *sum += val;
            }
        }
        Self {
            pieces,
            unexpanded_len: pieces.len(),
            unexpanded_bound,
            heap: BinaryHeap::new(),
            expanded_bound: [0.0; PERIODS],
            receiver_bounds,
            place,
            attributes,
            max_weight,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.heap.is_empty() && self.unexpanded_len == 0
    }

    pub(crate) fn remaining_bound(&self) -> [f64; PERIODS] {
        std::array::from_fn(|period| self.expanded_bound[period] + self.unexpanded_bound[period])
    }

    fn expand_one(&mut self) {
        self.unexpanded_len -= 1;
        let piece_index = self.unexpanded_len;
        let candidate = &self.pieces[piece_index];
        for (sum, val) in self.unexpanded_bound.iter_mut().zip(candidate.bound) {
            *sum = (*sum - val).max(0.0);
        }
        let attr = &self.attributes[candidate.attribute];
        let spread = candidate.spread();
        for (rx, (receiver, receiver_bound)) in self
            .place
            .receivers
            .iter()
            .zip(self.receiver_bounds)
            .enumerate()
        {
            let distance = candidate.distance_from(receiver.position);
            if distance > GROUND_REACH_M {
                continue;
            }
            let raw = received_energy_bound(&attr.energy, spread, distance, receiver_bound);
            let w_bound: [f64; PERIODS] =
                std::array::from_fn(|period| receiver.weight * raw[period]);
            for (sum, val) in self.expanded_bound.iter_mut().zip(w_bound) {
                *sum += val;
            }
            self.heap.push(PairCand {
                piece: piece_index,
                rx,
                w_bound,
                order: lden_energy(&w_bound),
            });
        }
    }

    pub(crate) fn pop(&mut self) -> Option<PairCand> {
        while self.unexpanded_len > 0 {
            let top_piece_ceiling = self.max_weight * self.pieces[self.unexpanded_len - 1].order;
            if self
                .heap
                .peek()
                .is_some_and(|p| p.order >= top_piece_ceiling)
            {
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

    pub(crate) fn push_back(&mut self, pair: PairCand) {
        for (sum, val) in self.expanded_bound.iter_mut().zip(pair.w_bound) {
            *sum += val;
        }
        self.heap.push(pair);
    }
}
