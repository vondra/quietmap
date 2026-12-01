//! Exact source energies and weighted receiver spectra on the card, with CPU fallback for refused pairs.
//!
//! The card as the painter's batch (`paint::exact::Batch`): a batch's pairs evaluated on the GPU in
//! order of source, so a warp takes one source at neighbouring receivers; a pair the card cannot
//! take (a buffer too small, a tile it would refuse) is evaluated on the CPU.
//! Sampled quiet pairs carry importance weights for their bands; their energies stay unweighted.

use crate::aircraft::DeviceFlightBoxes;
use crate::device::{DeviceSquare, Gpu, PAIR_SUMS, POINT_BANDS, PairResults};
use crate::eval_slot::BandsResults;
use crate::loudness::LOUDNESS_FLOATS;
use paint::exact::{Batch, Evaluated, LAYERS, Pair, PairEnergy, Point, add_bands, whole_energy};
use paint::flight_boxes::{FlightBoxes, FlightRequest};
use paint::flights::FlightSums;
use paint::square::Square;
use physics::bands::{BANDS, PERIODS};
use popup::evaluate::Scratch;
use rayon::prelude::*;
use std::sync::{Arc, Mutex, PoisonError};

/// Pairs one launch takes: 160 bytes per pair, 24 per ray, 576 per reached point and 268 per
/// receiver.
const PAIRS_PER_LAUNCH: usize = 2_000_000;

#[path = "hum_pairs.rs"]
mod hum_pairs;

/// Exact layout identity of an uploaded `FlightBoxes` table, preventing collisions between
/// layouts with equal band totals but different per-tile offsets or box order.
#[derive(PartialEq, Eq)]
struct FlightBoxesKey {
    lists: Vec<[[Vec<usize>; 2]; 2]>,
    coarse_m_bits: u64,
}

impl FlightBoxesKey {
    fn from_boxes(boxes: &FlightBoxes) -> Self {
        Self {
            lists: boxes.lists.clone(),
            coarse_m_bits: boxes.coarse_m.to_bits(),
        }
    }

    fn matches(&self, boxes: &FlightBoxes) -> bool {
        self.coarse_m_bits == boxes.coarse_m.to_bits() && self.lists == boxes.lists
    }
}

struct CachedFlightBoxes {
    key: FlightBoxesKey,
    boxes: Arc<DeviceFlightBoxes>,
}

pub struct GpuBatch<'a> {
    pub gpu: &'a Gpu,
    pub device_square: &'a DeviceSquare,
    pub square: &'a Square<'a>,
    /// The square's aircraft boxes uploaded for the last `FlightBoxes` layout key.
    flight_boxes: Mutex<Option<CachedFlightBoxes>>,
}

impl<'a> GpuBatch<'a> {
    pub fn new(gpu: &'a Gpu, device_square: &'a DeviceSquare, square: &'a Square<'a>) -> Self {
        GpuBatch {
            gpu,
            device_square,
            square,
            flight_boxes: Mutex::new(None),
        }
    }
}

/// The pairs' indices by candidate, each candidate's by point as [`Batch::evaluate`] takes them: a
/// counting sort, where sorting the indices by candidate and point read a pass's millions of pairs at
/// random again and again.
fn by_candidate(pairs: &[Pair], candidates: usize) -> Vec<u32> {
    let mut starts = vec![0u32; candidates + 1];
    for pair in pairs {
        starts[pair.candidate as usize + 1] += 1;
    }
    for at in 0..candidates {
        starts[at + 1] += starts[at];
    }
    let mut order = vec![0u32; pairs.len()];
    for (k, pair) in pairs.iter().enumerate() {
        let slot = &mut starts[pair.candidate as usize];
        order[*slot as usize] = k as u32;
        *slot += 1;
    }
    order
}

/// One launch's inputs as the card takes them: each of its points' receiver once (with its band
/// slot), and per pair its candidate, receiver and optional non-unit weight.
#[derive(Default)]
struct LaunchInputs {
    receivers: Vec<[f64; 2]>,
    own: Vec<u64>,
    point_of_receiver: Vec<u32>,
    candidates: Vec<u32>,
    receiver_of_pair: Vec<u32>,
    weights: Vec<f32>,
    /// Each point's receiver in this launch (`u32::MAX`: none), cleared after each gather.
    receiver_of_point: Vec<u32>,
    points: Vec<u32>,
}

impl LaunchInputs {
    fn band_weights(&self) -> Option<&[f32]> {
        (!self.weights.is_empty()).then_some(self.weights.as_slice())
    }

    /// The launch's pairs' inputs, each pair read once (`slot_of` each point's slot), each point's
    /// receiver once in the order its pairs first come.
    fn gather(&mut self, launch: &[u32], (points, pairs): (&[Point], &[Pair]), slot_of: &[u32]) {
        self.receivers.clear();
        self.own.clear();
        self.point_of_receiver.clear();
        self.candidates.clear();
        self.receiver_of_pair.clear();
        self.weights.clear();
        self.candidates.reserve(launch.len());
        self.receiver_of_pair.reserve(launch.len());
        self.receiver_of_point.resize(points.len(), u32::MAX);
        for (idx, &k) in launch.iter().enumerate() {
            let pair = &pairs[k as usize];
            let receiver = &mut self.receiver_of_point[pair.point as usize];
            if *receiver == u32::MAX {
                let point = &points[pair.point as usize];
                *receiver = self.receivers.len() as u32;
                self.receivers.push(point.position);
                self.own.push(point.own_footprint);
                self.point_of_receiver.push(slot_of[pair.point as usize]);
                self.points.push(pair.point);
            }
            self.receiver_of_pair.push(*receiver);
            self.candidates.push(pair.candidate);
            let w = pair.band_weight as f32;
            if !self.weights.is_empty() {
                self.weights.push(w);
            } else if w != 1.0 {
                self.weights.reserve(launch.len());
                self.weights.resize(idx, 1.0);
                self.weights.push(w);
            }
        }
        for point in self.points.drain(..) {
            self.receiver_of_point[point as usize] = u32::MAX;
        }
    }
}

/// A launch's pairs' energies from its sums (a refused pair's replaced later by the CPU's).
fn unpack(launch: &[u32], sums: &[[f32; PAIR_SUMS]], energies: &mut [PairEnergy]) {
    for (&k, sums) in launch.iter().zip(sums) {
        energies[k as usize] = pair_energy(sums);
    }
}

fn pair_energy(sums: &[f32; PAIR_SUMS]) -> PairEnergy {
    let sum = |kind: usize| -> [f64; PERIODS] {
        std::array::from_fn(|p| f64::from(sums[kind * PERIODS + p]))
    };
    PairEnergy {
        mixed: sum(0),
        states: [sum(1), sum(2)],
    }
}

/// What a pass's launches leave.
struct Launched {
    /// The pairs' energies but the last launch's.
    energies: Vec<PairEnergy>,
    /// The pairs the card refused.
    refused: Vec<usize>,
    /// The reached points' bands (pinned host buffer returned to the GPU pool on drop).
    bands: BandsResults,
    /// The last launch's pinned results, to unpack.
    last_results: Option<PairResults>,
}

impl GpuBatch<'_> {
    /// The pairs launched in `order` on the card (`slot_of` each point's slot among the `reached`,
    /// `gathered` the first launch's inputs). While the card evaluates a launch, a thread beside it
    /// unpacks the one before and gathers the one after, the first making the pass's energies: on
    /// the pass's thread between its launches, the pairs read at random, they kept the card waiting
    /// while the other passes sounded on the cores; made before the turn, a waiting pass's energies
    /// filled memory. No rayon there: an evaluation on a rayon worker would wait for the thread
    /// while its work waited for the pool.
    fn launch(
        &self,
        (points, pairs): (&[Point], &[Pair]),
        order: &[u32],
        (slot_of, reached): (&[u32], usize),
        mut gathered: LaunchInputs,
    ) -> Result<Launched, String> {
        let bands_len = POINT_BANDS * reached;
        let launches: Vec<&[u32]> = order.chunks(PAIRS_PER_LAUNCH).collect();
        if launches.is_empty() {
            return Ok(Launched {
                energies: Vec::new(),
                refused: Vec::new(),
                bands: self.gpu.acquire_bands_host(0)?,
                last_results: None,
            });
        }
        let (mut device_bands_guard, bands_allocated) = self.gpu.acquire_bands(reached)?;
        let device_bands = device_bands_guard
            .buf
            .as_mut()
            .expect("device bands allocated");
        let mut host_bands = self.gpu.acquire_bands_host(bands_len)?;
        let mut gathering = LaunchInputs::default();
        let (mut energies, mut refused) = (Vec::new(), Vec::new());
        let mut evaluated: Option<(&[u32], PairResults)> = None;
        for (at, &launch) in launches.iter().enumerate() {
            let zero_bands_len = if at == 0 { bands_len } else { 0 };
            let is_last = at + 1 == launches.len();
            let download_bands = is_last.then(|| {
                host_bands
                    .buf
                    .as_mut()
                    .expect("host bands allocated")
                    .as_mut_slice(bands_len)
            });
            let results = std::thread::scope(|scope| {
                scope.spawn(|| {
                    if energies.is_empty() {
                        energies = vec![PairEnergy::default(); pairs.len()];
                    }
                    if let Some((prev_launch, prev_results)) = evaluated.take() {
                        unpack(prev_launch, prev_results.sums(), &mut energies);
                    }
                    if let Some(next) = launches.get(at + 1) {
                        gathering.gather(next, (points, pairs), slot_of);
                    }
                });
                self.gpu.evaluate_pairs_inner(
                    self.device_square,
                    (
                        &gathered.receivers,
                        &gathered.own,
                        &gathered.point_of_receiver,
                    ),
                    (
                        &gathered.candidates,
                        &gathered.receiver_of_pair,
                        gathered.band_weights(),
                    ),
                    device_bands,
                    None,
                    zero_bands_len,
                    download_bands,
                    at == 0 && bands_allocated,
                )
            })?;
            refused.extend(
                (launch.iter().zip(results.failed()))
                    .filter(|&(_, &failed)| failed != 0)
                    .map(|(&k, _)| k as usize),
            );
            evaluated = Some((launch, results));
            std::mem::swap(&mut gathered, &mut gathering);
        }
        Ok(Launched {
            energies,
            refused,
            bands: host_bands,
            last_results: evaluated.map(|(_, results)| results),
        })
    }
}

impl Batch for GpuBatch<'_> {
    fn evaluate(&self, points: &[Point], pairs: &[Pair]) -> Result<Evaluated, String> {
        let order = by_candidate(pairs, self.square.candidates.len());
        // The card sums bands for the points the pairs reach alone, each at its slot: a pass of a
        // few pairs read back the bands of all its 65,536 points.
        let mut slot_of = vec![u32::MAX; points.len()];
        let mut reached: Vec<usize> = Vec::new();
        for pair in pairs {
            let at = pair.point;
            if slot_of[at as usize] == u32::MAX {
                slot_of[at as usize] = reached.len() as u32;
                reached.push(at as usize);
            }
        }
        // The card's turn for the launches alone: the pairs sorted and the first launch's gathered
        // before them, the last launch's unpacked and the refused ones evaluated after, on the
        // cores beside the other evaluations' launches.
        let mut first = LaunchInputs::default();
        first.gather(
            &order[..order.len().min(PAIRS_PER_LAUNCH)],
            (points, pairs),
            &slot_of,
        );
        let Launched {
            mut energies,
            refused,
            bands: flat,
            last_results,
        } = (self.gpu.turns)
            .in_turn(|| self.launch((points, pairs), &order, (&slot_of, reached.len()), first))?;
        if let (Some(launch), Some(results)) = (order.chunks(PAIRS_PER_LAUNCH).last(), last_results)
        {
            unpack(launch, results.sums(), &mut energies);
        }
        let mut bands = vec![[[[0.0; BANDS]; PERIODS]; LAYERS]; points.len()];
        for (&at, point) in reached
            .iter()
            .zip(flat.as_slice().chunks_exact(LAYERS * PERIODS * BANDS))
        {
            bands[at] = std::array::from_fn(|l| {
                std::array::from_fn(|p| {
                    std::array::from_fn(|b| f64::from(point[(l * PERIODS + p) * BANDS + b]))
                })
            });
        }
        let cpu: Vec<_> = refused
            .par_iter()
            .map_init(Scratch::default, |scratch, &k| {
                let Pair {
                    point: at,
                    candidate: index,
                    ..
                } = pairs[k];
                whole_energy(self.square, &points[at as usize], index, scratch)
            })
            .collect::<Result<_, String>>()?;
        for (&k, (energy, pair_bands)) in refused.iter().zip(cpu) {
            let Pair {
                point: at,
                candidate: index,
                ..
            } = pairs[k];
            energies[k] = energy;
            add_bands(
                self.square,
                &mut bands[at as usize],
                index,
                &pair_bands,
                pairs[k].band_weight,
            );
        }
        Ok(Evaluated {
            pairs: energies,
            bands,
        })
    }

    fn pair_spectra(
        &self,
        points: &[Point],
        pairs: &[Pair],
    ) -> Result<Vec<(PairEnergy, popup::evaluate::Bands)>, String> {
        hum_pairs::evaluate(self, points, pairs)
    }

    fn loudness(
        &self,
        input: &[f32],
        offsets: &[u64],
    ) -> Result<Vec<[f32; LOUDNESS_FLOATS]>, String> {
        self.gpu.pixel_loudness(input, offsets)
    }

    fn flight_sums(
        &self,
        square: &Square,
        boxes: &FlightBoxes,
        requests: &[FlightRequest],
    ) -> Result<Vec<[FlightSums; 2]>, String> {
        assert!(
            std::ptr::eq(square, self.square),
            "GpuBatch::flight_sums called with a square other than the batch's own"
        );
        let cached = self
            .flight_boxes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|entry| entry.key.matches(boxes))
            .map(|entry| Arc::clone(&entry.boxes));
        let device_boxes = match cached {
            Some(uploaded) => uploaded,
            None => {
                let uploaded = Arc::new(DeviceFlightBoxes::upload(self.gpu, square, boxes)?);
                *self
                    .flight_boxes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(CachedFlightBoxes {
                    key: FlightBoxesKey::from_boxes(boxes),
                    boxes: Arc::clone(&uploaded),
                });
                uploaded
            }
        };
        self.gpu.flight_sums(square, boxes, &device_boxes, requests)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_boxes_cache_key_distinguishes_layouts_with_equal_totals() {
        let layout_a = FlightBoxes {
            lists: vec![
                [[vec![0, 1], vec![]], [vec![], vec![]]],
                [[vec![2], vec![]], [vec![], vec![]]],
            ],
            occupied: [true, false],
            coarse_m: 380.0,
        };
        let layout_b = FlightBoxes {
            lists: vec![
                [[vec![0], vec![]], [vec![], vec![]]],
                [[vec![1, 2], vec![]], [vec![], vec![]]],
            ],
            occupied: [true, false],
            coarse_m: 380.0,
        };
        let layout_permuted = FlightBoxes {
            lists: vec![
                [[vec![1, 0], vec![]], [vec![], vec![]]],
                [[vec![2], vec![]], [vec![], vec![]]],
            ],
            occupied: [true, false],
            coarse_m: 380.0,
        };
        let layout_other_spacing = FlightBoxes {
            lists: layout_a.lists.clone(),
            occupied: [true, false],
            coarse_m: 760.0,
        };
        let key = FlightBoxesKey::from_boxes(&layout_a);
        assert!(key.matches(&layout_a));
        assert!(!key.matches(&layout_b));
        assert!(!key.matches(&layout_permuted));
        assert!(!key.matches(&layout_other_spacing));
    }
}
