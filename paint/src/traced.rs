//! A pass's points traced: each one's block's exact sources loud there, and its block's deeper list where the transfers change much of its sound.

use crate::blocks::{Block, admit_deeper};
use crate::exact::{Evaluated, LAYERS, Pair, PairEnergy, Point, PointBands, evaluate_all};
use crate::paint::corner_weights;
use crate::points::PointPainter;
use physics::bands::lden_energy;
use rayon::prelude::*;
use std::borrow::Borrow;
use std::sync::atomic::Ordering;

/// One round of tracing: each point's sources (sorted), where its pairs start among the round's,
/// the pairs' energies and the points' bands.
struct Round {
    lists: Vec<Vec<u32>>,
    starts: Vec<usize>,
    evaluated: Evaluated,
}

impl Round {
    /// Traces `lists[k]` at `points[k]`.
    fn trace(
        painter: &PointPainter,
        points: &[Point],
        lists: Vec<Vec<u32>>,
    ) -> Result<Self, String> {
        let pairs: Vec<Pair> = (lists.iter().enumerate())
            .flat_map(|(k, list)| list.iter().map(move |&index| Pair::new(k as u32, index)))
            .collect();
        painter.pairs.fetch_add(pairs.len(), Ordering::Relaxed);
        let evaluated = evaluate_all(painter.square, points, &pairs, painter.batch)?;
        let mut end = 0;
        let starts = (lists.iter())
            .map(|list| {
                end += list.len();
                end - list.len()
            })
            .collect();
        Ok(Self {
            lists,
            starts,
            evaluated,
        })
    }

    /// Point `k`'s sources, their energies and its bands.
    fn at(&self, k: usize) -> (&[u32], &[PairEnergy], &PointBands) {
        let pairs = self.starts[k]..self.starts[k] + self.lists[k].len();
        let evaluated = &self.evaluated;
        (&self.lists[k], &evaluated.pairs[pairs], &evaluated.bands[k])
    }
}

/// A point that traced deeper: its deeper block (among [`Traced::deeper_blocks`]) and its sources
/// of both rounds together (sorted), their energies and its bands.
struct Deeper {
    block: usize,
    sources: Vec<u32>,
    energies: Vec<PairEnergy>,
    bands: PointBands,
}

/// What a pass's points traced: `places[k]` is point `k`'s block's slot among `blocks` and its
/// pixel (row-major).
pub(crate) struct Traced<'a, B> {
    blocks: &'a [B],
    places: &'a [(usize, usize)],
    first: Round,
    deeper_blocks: Vec<Block>,
    deeper: Vec<Deeper>,
    /// Each point's place among `deeper`, `u32::MAX` for one that did not trace deeper.
    deeper_of: Vec<u32>,
}

/// A traced source's Lden energy among a point's `sources` (sorted) and their `energies`,
/// queried in ascending source-index order (as `Block::far` is sorted) with a galloping cursor.
pub(crate) fn heard_among<'a>(
    sources: &'a [u32],
    energies: &'a [PairEnergy],
) -> impl FnMut(u32) -> Option<f64> + 'a {
    let mut cursor = 0usize;
    move |index| {
        if cursor >= sources.len() {
            return None;
        }
        let current = sources[cursor];
        if current == index {
            cursor += 1;
            return Some(lden_energy(&energies[cursor - 1].mixed));
        }
        if current > index {
            return None;
        }
        // Advance linearly a few steps before binary-searching the tail.
        let mut step = 1usize;
        while cursor + step < sources.len() && sources[cursor + step] < index {
            cursor += step;
            step <<= 1;
        }
        let hi = (cursor + step).min(sources.len());
        let lo = cursor + 1;
        let offset = sources[lo..hi].partition_point(|&s| s < index);
        cursor = lo + offset;
        if cursor < sources.len() && sources[cursor] == index {
            let at = cursor;
            cursor += 1;
            Some(lden_energy(&energies[at].mixed))
        } else {
            None
        }
    }
}

impl<'a, B: Borrow<Block> + Sync> Traced<'a, B> {
    /// Traces at every outdoor point its block's exact sources loud there; then, when
    /// `allow_deeper` holds and the transfers change much of a point's ground sound
    /// (`Reaching::deeper_layers`), what its block's deeper list adds for the affected layers.
    pub fn trace(
        painter: &PointPainter,
        blocks: &'a [B],
        points: &[Point],
        places: &'a [(usize, usize)],
        allow_deeper: bool,
    ) -> Result<Self, String> {
        let square = painter.square;
        let loud = |k: usize, index: u32| square.loud(index, points[k].position, &points[k].bound);
        let lists: Vec<Vec<u32>> = (0..points.len())
            .into_par_iter()
            .map(|k| {
                if points[k].own_footprint != 0 {
                    return Vec::new();
                }
                let exact = &blocks[places[k].0].borrow().exact;
                exact
                    .iter()
                    .copied()
                    .filter(|&index| !points[k].excludes_candidate(index) && loud(k, index))
                    .collect()
            })
            .collect();
        let first = Round::trace(painter, points, lists)?;
        if !allow_deeper {
            painter.points.fetch_add(points.len(), Ordering::Relaxed);
            return Ok(Self {
                blocks,
                places,
                first,
                deeper_blocks: Vec::new(),
                deeper: Vec::new(),
                deeper_of: vec![u32::MAX; points.len()],
            });
        }
        let asks: Vec<u8> = (0..points.len())
            .into_par_iter()
            .map(|k| {
                let block: &Block = blocks[places[k].0].borrow();
                if points[k].own_footprint != 0 || block.left_groups.is_empty() {
                    return 0;
                }
                let (sources, energies, _) = first.at(k);
                let (_, _, (fx, fy)) = painter.place_of(places[k].1);
                let reaching =
                    block.reaching(corner_weights(fx, fy), heard_among(sources, energies));
                let mut traced_by_layer = [0.0; LAYERS];
                for (&index, energy) in sources.iter().zip(energies) {
                    traced_by_layer[square.candidates[index as usize].layer as usize] +=
                        lden_energy(&energy.mixed);
                }
                reaching.deeper_layers(traced_by_layer)
            })
            .collect();
        // The asking points' blocks, each once, with a point of it (its corners' place) and the
        // union of layers asked deeper across its points.
        let mut slot_entries: Vec<(usize, usize, u8)> = (0..points.len())
            .filter(|&k| asks[k] != 0)
            .map(|k| (places[k].0, k, asks[k]))
            .collect();
        slot_entries.sort_unstable_by_key(|&(slot, k, _)| (slot, k));
        let mut slots: Vec<(usize, usize, u8)> = Vec::new();
        for (slot, k, mask) in slot_entries {
            match slots.last_mut() {
                Some((last_slot, _, last_mask)) if *last_slot == slot => *last_mask |= mask,
                _ => slots.push((slot, k, mask)),
            }
        }
        let deeper_blocks: Vec<Block> = (slots.par_iter())
            .map(|&(slot, k, mask)| {
                let (_, around, _) = painter.place_of(places[k].1);
                let corners = around.map(|at| &painter.corners.corners[at]);
                admit_deeper(blocks[slot].borrow(), corners, mask)
            })
            .collect();
        let deeper_block = |k: usize| {
            (slots.binary_search_by_key(&places[k].0, |&(slot, _, _)| slot))
                .expect("an asking block")
        };
        let more: Vec<Vec<u32>> = (0..points.len())
            .into_par_iter()
            .map(|k| {
                if asks[k] == 0 {
                    return Vec::new();
                }
                let exact = &deeper_blocks[deeper_block(k)].exact;
                (exact.iter().copied())
                    .filter(|&index| !points[k].excludes_candidate(index))
                    .filter(|index| first.lists[k].binary_search(index).is_err())
                    .filter(|&index| loud(k, index))
                    .collect()
            })
            .collect();
        let second = match more.iter().all(Vec::is_empty) {
            true => None,
            false => Some(Round::trace(painter, points, more)?),
        };
        let asking: Vec<usize> = (0..points.len()).filter(|&k| asks[k] != 0).collect();
        let deeper: Vec<Deeper> = (asking.par_iter())
            .map(|&k| {
                let (sources, energies, bands) = first.at(k);
                let mut both: Vec<(u32, PairEnergy)> =
                    (sources.iter().copied().zip(energies.iter().copied())).collect();
                let mut bands = *bands;
                if let Some(second) = &second {
                    let (sources, energies, more) = second.at(k);
                    both.extend(sources.iter().copied().zip(energies.iter().copied()));
                    for (sum, value) in (bands.as_flattened_mut().as_flattened_mut().iter_mut())
                        .zip(more.as_flattened().as_flattened())
                    {
                        *sum += value;
                    }
                }
                // Two sorted runs: the stable sort merges them.
                both.sort_by_key(|&(index, _)| index);
                let (sources, energies) = both.into_iter().unzip();
                Deeper {
                    block: deeper_block(k),
                    sources,
                    energies,
                    bands,
                }
            })
            .collect();
        let mut deeper_of = vec![u32::MAX; points.len()];
        for (place, &k) in asking.iter().enumerate() {
            deeper_of[k] = place as u32;
        }
        painter.points.fetch_add(points.len(), Ordering::Relaxed);
        painter.deeper.fetch_add(deeper.len(), Ordering::Relaxed);
        Ok(Self {
            blocks,
            places,
            first,
            deeper_blocks,
            deeper,
            deeper_of,
        })
    }

    /// Point `k`'s block as it traced it, its sources (sorted), their energies and its bands.
    pub fn at(&self, k: usize) -> (&Block, &[u32], &[PairEnergy], &PointBands) {
        match self.deeper.get(self.deeper_of[k] as usize) {
            Some(deeper) => (
                &self.deeper_blocks[deeper.block],
                &deeper.sources,
                &deeper.energies,
                &deeper.bands,
            ),
            None => {
                let (sources, energies, bands) = self.first.at(k);
                (
                    self.blocks[self.places[k].0].borrow(),
                    sources,
                    energies,
                    bands,
                )
            }
        }
    }
}
