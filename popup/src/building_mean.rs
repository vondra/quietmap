//! Exterior-anchored façade-mean building answer over every exposed CNOSSOS-EU 2.8 receiver.
//!
//! Anchors the frame, tile rings, weather, candidate bounds, sampling seed and surroundings to the
//! building's physical exterior on the global step lattice so any click inside one building yields
//! one answer. Reuses [`crate::selection`] and [`crate::sampling::BoundSample`] on one shared
//! exterior candidate list (bounded conservatively by segment-to-box gap) and evaluates normal
//! per-receiver aircraft with tiles and tracks read once.

use crate::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver, FLIGHT_KINDS};
use crate::aircraft::flights::FlightTotals;
use crate::aircraft::horizons::{Horizons, TERRAIN_REACH_M};
use crate::aircraft::rolls::{ROLL_REACH_M, RollSums, prepare as prepare_rolls, roll_sums};
use crate::aircraft::{FlightPasses, RingTile, reads_fine_boxes, ring_aircraft_building};
use crate::answer::{Options, RECEIVER_HEIGHT_M, display_fields_of, rings_needed};
use crate::building::{BuildingClick, Facade};
use crate::candidates::{
    Attributes, Candidate, DisplayRef, GROUND_REACH_M, TileCandidates, collect_for_box,
};
use crate::distribution::Distribution;
use crate::evaluate::{Bands, Received, Receiver, Scratch, period_sums, received_bands};
use crate::lines::whole_lines;
use crate::listing::list_source;
use crate::loudness::{FlightSound, Loudness, curves, layer_curves, layer_sounds, place_loudness};
use crate::obstacles::{FacadeReceiver, Footprint, Scene, exterior_anchor_and_seed};
use crate::percentiles::{Group, Line, Passes, Percentiles, Resolution, click_lines, passes_at};
use crate::release::{Release, RingFiles};
use crate::rows::Row;
use crate::sampling::BoundSample;
use crate::scene::Ground;
use crate::selection::{
    LayerSelection, MINIMUM_BATCH, OMITTED_ENERGY_FRACTION, PROVEN_ROUND_LIMIT, evaluation_order,
    loudest_pieces,
};
use crate::shares::row_shares;
use crate::surroundings;
use crate::update::{
    CONTRIBUTORS_SHOWN, Contributor, LayerAnswer, Statistics, Update, all_contributors,
    empty_answer, listed, ranked_contributors, set_unlisted,
};
use physics::bands::{PERIODS, lden_energy};
use physics::bound::receiver_bound;
use physics::doc29::atmosphere::{PlaceAtmosphere, place_rates_db_per_m};
use physics::weather::PlaceWeather;
use rayon::prelude::*;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};
use tiles::aircraft::Aircraft;
use tiles::geo::{LocalFrame, Mercator, TileId};
use tiles::sources::{Layer, Sources};
use tiles::terrain::Terrain;
use tiles::{Kind, obstacles::Obstacles};

/// One exposed façade receiver of the building, with its wall length weight and local parameters.
#[derive(Clone, Copy)]
struct Wall {
    facade: Facade,
    weight_m: f64,
}

/// Shared candidate list for one layer across all exposed façade receivers of a building.
struct SharedLayer {
    layer: Layer,
    pending: Vec<Candidate>,
    receivers: Vec<LayerSelection>,
    /// Bounds of candidates already skipped by each receiver after it proved satisfaction.
    omitted_carry: Vec<[f64; PERIODS]>,
    candidates_seen: usize,
}

/// Layer evaluation order: loud dominant layers first so quieter layers know each wall's total.
const LAYER_EVAL_ORDER: [Layer; 6] = [
    Layer::Road,
    Layer::Building,
    Layer::Railway,
    Layer::Industry,
    Layer::Ship,
    Layer::Aircraft,
];

impl SharedLayer {
    fn new(layer: Layer, count: usize) -> Self {
        Self {
            layer,
            pending: Vec::new(),
            receivers: (0..count).map(|_| LayerSelection::new(layer)).collect(),
            omitted_carry: vec![[0.0; PERIODS]; count],
            candidates_seen: 0,
        }
    }

    fn pending_bound(&self) -> [f64; PERIODS] {
        let mut sum = [0.0; PERIODS];
        for candidate in &self.pending {
            for (total, bound) in sum.iter_mut().zip(candidate.bound) {
                *total += bound;
            }
        }
        sum
    }

    fn satisfied(&self, rx: usize, remaining_bound: &[f64; PERIODS], exact: bool) -> bool {
        if exact || remaining_bound.iter().all(|&b| b == 0.0) {
            return remaining_bound.iter().all(|&b| b == 0.0);
        }
        let answer = self.receivers[rx].answer_energy();
        let carry = &self.omitted_carry[rx];
        (0..PERIODS).all(|p| remaining_bound[p] + carry[p] <= OMITTED_ENERGY_FRACTION * answer[p])
    }

    fn fewest_to_satisfy_from(
        &self,
        rx: usize,
        cursor: usize,
        remaining_bound: &[f64; PERIODS],
    ) -> usize {
        let mut remaining: [f64; PERIODS] =
            std::array::from_fn(|p| remaining_bound[p] + self.omitted_carry[rx][p]);
        let mut evaluated = self.receivers[rx].answer_energy();
        for (taken, candidate) in self.pending[..cursor].iter().rev().enumerate() {
            if (0..PERIODS).all(|p| remaining[p] <= OMITTED_ENERGY_FRACTION * evaluated[p]) {
                return taken;
            }
            for p in 0..PERIODS {
                remaining[p] -= candidate.bound[p];
                evaluated[p] += candidate.bound[p];
            }
        }
        cursor
    }
}

/// Evaluates one `(rx, candidate)` pair using exact distance from `receiver.position`.
fn eval_candidate_at(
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

/// Runs the popup's exact stop rule and `BoundSample` over one shared candidate list per layer for
/// all exposed façade receivers, using per-receiver cursors (so sampled walls are never dragged
/// through proven batches) and correlated building-mean + per-receiver-total convergence.
fn select_building(
    layers: &mut [SharedLayer],
    receivers: &[Receiver<'_, '_>],
    walls: &[Wall],
    total_weight_m: f64,
    attributes: &Attributes,
    exact: bool,
    seed: u64,
) -> Result<(), String> {
    let count = receivers.len();
    let weights: Vec<f64> = walls.iter().map(|w| w.weight_m / total_weight_m).collect();

    for layer_kind in LAYER_EVAL_ORDER {
        let li = layer_kind as usize;
        if layers[li].pending.is_empty() {
            continue;
        }
        // Sum already-known energy from all other layers at each receiver so quieter layers need
        // not oversample below 0.05 dB of either the building layer mean or any wall's total.
        let mut other_energy = vec![[0.0; PERIODS]; count];
        for (oi, other) in layers.iter().enumerate() {
            if oi == li {
                continue;
            }
            for (rx, slot) in other_energy.iter_mut().enumerate() {
                let ans = other.receivers[rx].answer_energy();
                for (total, value) in slot.iter_mut().zip(ans) {
                    *total += value;
                }
            }
        }

        let layer = &mut layers[li];
        layer.pending.par_sort_unstable_by(evaluation_order);
        let n_pending = layer.pending.len();
        let mut prefix_bounds: Vec<[f64; PERIODS]> = Vec::with_capacity(n_pending + 1);
        let mut acc_b = [0.0; PERIODS];
        prefix_bounds.push(acc_b);
        for c in &layer.pending {
            for (total, bound) in acc_b.iter_mut().zip(c.bound) {
                *total += bound;
            }
            prefix_bounds.push(acc_b);
        }

        let mut cursor = vec![n_pending; count];
        let mut taken = vec![0usize; count];
        let mut sampled = vec![false; count];

        // Building-level proven check helper: true when the building's weighted omitted sum is
        // <= 0.1 dB of the building's layer energy AND no wall's omitted bound exceeds 0.1 dB of
        // that wall's total energy.
        let building_proven_done =
            |layer: &SharedLayer, cursor: &[usize], sampled: &[bool]| -> bool {
                if exact {
                    return false;
                }
                let mut bldg_omitted = [0.0; PERIODS];
                let mut bldg_ans = [0.0; PERIODS];
                for rx in 0..count {
                    let ans = layer.receivers[rx].answer_energy();
                    let rem = prefix_bounds[cursor[rx]];
                    let carry = layer.omitted_carry[rx];
                    for p in 0..PERIODS {
                        bldg_omitted[p] += weights[rx] * (rem[p] + carry[p]);
                        bldg_ans[p] += weights[rx] * ans[p];
                    }
                }
                if !(0..PERIODS).all(|p| bldg_omitted[p] <= OMITTED_ENERGY_FRACTION * bldg_ans[p]) {
                    return false;
                }
                for rx in 0..count {
                    if sampled[rx] {
                        continue;
                    }
                    let ans = layer.receivers[rx].answer_energy();
                    let rem = prefix_bounds[cursor[rx]];
                    let carry = layer.omitted_carry[rx];
                    if !(0..PERIODS).all(|p| {
                        rem[p] + carry[p]
                            <= OMITTED_ENERGY_FRACTION * (ans[p] + other_energy[rx][p])
                    }) {
                        return false;
                    }
                }
                true
            };

        loop {
            if building_proven_done(layer, &cursor, &sampled) {
                break;
            }
            let mut tasks: Vec<(usize, usize)> = Vec::new();
            let mut next_cursor = cursor.clone();
            for rx in 0..count {
                if sampled[rx] || cursor[rx] == 0 {
                    continue;
                }
                let rem = &prefix_bounds[cursor[rx]];
                if layer.satisfied(rx, rem, exact) {
                    continue;
                }
                let take = if exact {
                    cursor[rx]
                } else {
                    layer
                        .fewest_to_satisfy_from(rx, cursor[rx], rem)
                        .max(MINIMUM_BATCH)
                        .min(cursor[rx])
                };
                if !exact && taken[rx] + take > PROVEN_ROUND_LIMIT {
                    sampled[rx] = true;
                    continue;
                }
                let start = cursor[rx] - take;
                for ci in start..cursor[rx] {
                    tasks.push((rx, ci));
                }
                next_cursor[rx] = start;
                taken[rx] += take;
            }
            if tasks.is_empty() {
                break;
            }
            let results: Vec<Result<Option<(Candidate, Received)>, String>> = tasks
                .par_iter()
                .map_init(Scratch::default, |scratch, &(rx, ci)| {
                    eval_candidate_at(&receivers[rx], &layer.pending[ci], attributes, scratch)
                })
                .collect();
            for ((rx, _), result) in tasks.into_iter().zip(results) {
                if let Some((local, received)) = result? {
                    layer.receivers[rx].add(&local, &received);
                } else {
                    layer.receivers[rx].covered += 1;
                }
            }
            cursor = next_cursor;
        }

        // Record carried bounds for non-sampled receivers that still have unevaluated prefix.
        let mut active: Vec<usize> = Vec::new();
        for rx in 0..count {
            if sampled[rx] && cursor[rx] > 0 {
                active.push(rx);
            } else if cursor[rx] > 0 {
                let rem = prefix_bounds[cursor[rx]];
                for (carry, value) in layer.omitted_carry[rx].iter_mut().zip(rem) {
                    *carry += value;
                }
            }
        }

        if !active.is_empty() {
            let max_cursor = active.iter().map(|&rx| cursor[rx]).max().unwrap_or(0);
            let already_prefix: Vec<usize> =
                active.iter().map(|&rx| max_cursor - cursor[rx]).collect();
            let mut rest: Vec<Candidate> = layer.pending.drain(..max_cursor).collect();
            rest.reverse();
            sample_rest_shared(
                layer,
                &rest,
                &active,
                &already_prefix,
                &weights,
                &other_energy,
                receivers,
                attributes,
                seed ^ (li as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
            )?;
        }
        layer.pending.clear();
    }
    Ok(())
}

type SampleEvaluations = HashMap<usize, ([f64; PERIODS], Option<(Candidate, Received)>)>;
type ParsedRing<'a> = (Vec<(usize, TileId, Sources<'a>)>, Vec<RingTile<'a>>);

/// Shared `BoundSample` over `rest` for all receivers in `active`, converging per receiver and
/// stopping early once the correlated building layer mean AND every remaining wall's total energy
/// are within `BoundSample`'s 0.05 dB tolerance.
#[allow(clippy::too_many_arguments)]
fn sample_rest_shared(
    layer: &mut SharedLayer,
    rest: &[Candidate],
    active: &[usize],
    already_prefix: &[usize],
    weights: &[f64],
    other_energy: &[[f64; PERIODS]],
    receivers: &[Receiver<'_, '_>],
    attributes: &Attributes,
    seed: u64,
) -> Result<(), String> {
    let orders: Vec<f64> = rest.iter().map(|candidate| candidate.order).collect();
    let mut sample = BoundSample::new(seed);
    let mut evaluated: Vec<SampleEvaluations> = (0..active.len()).map(|_| HashMap::new()).collect();
    let mut done = vec![false; active.len()];
    let mut active_set = vec![false; receivers.len()];
    for &rx in active {
        active_set[rx] = true;
    }
    // Base weighted layer energy & variance from receivers NOT in `active` (already proven).
    let mut fixed_bldg_energy = [0.0; PERIODS];
    let mut fixed_bldg_var = [0.0; PERIODS];
    for rx in 0..receivers.len() {
        if !active_set[rx] {
            let a = weights[rx];
            let ans = layer.receivers[rx].answer_energy();
            for p in 0..PERIODS {
                fixed_bldg_energy[p] += a * ans[p];
                fixed_bldg_var[p] += a * a * layer.receivers[rx].variance[p];
            }
        }
    }

    let commit_slot = |slot: usize,
                       rx: usize,
                       layer: &mut SharedLayer,
                       round: &crate::sampling::SampleRound,
                       orders: &[f64],
                       estimate: [f64; PERIODS],
                       variance: [f64; PERIODS],
                       evaluated: &[SampleEvaluations]| {
        let sel = &mut layer.receivers[rx];
        for p in 0..PERIODS {
            sel.estimate[p] += estimate[p];
            sel.variance[p] += variance[p];
        }
        if !round.exhaustive {
            sel.covered += round.population;
        }
        for (idx, weight) in round.weights(orders) {
            if idx < already_prefix[slot] {
                continue;
            }
            let (energy, item) = &evaluated[slot][&idx];
            if round.exhaustive {
                if let Some((local, received)) = item {
                    sel.add(local, received);
                } else {
                    sel.covered += 1;
                }
                for (est, val) in sel.estimate.iter_mut().zip(energy) {
                    *est -= val;
                }
            } else {
                sel.evaluated += 1;
                if let Some((_, received)) = item {
                    let scaled: Bands = received
                        .bands
                        .map(|period| period.map(|band| band * weight));
                    sel.add_spectrum(&scaled);
                }
            }
        }
    };

    loop {
        let round = sample.round(&orders);
        let (first, certain) = (round.certain.start, round.certain.end);
        let unique_indices: Vec<usize> = (first..certain)
            .chain(round.draws.iter().copied())
            .collect::<BTreeSet<usize>>()
            .into_iter()
            .collect();
        let tasks: Vec<(usize, usize)> = (0..active.len())
            .filter(|&slot| !done[slot])
            .flat_map(|slot| {
                let seen = &evaluated[slot];
                let skip = already_prefix[slot];
                unique_indices
                    .iter()
                    .copied()
                    .filter(move |&idx| idx >= skip && !seen.contains_key(&idx))
                    .map(move |idx| (slot, idx))
            })
            .collect();
        let results: Vec<Result<Option<(Candidate, Received)>, String>> = tasks
            .par_iter()
            .map_init(Scratch::default, |scratch, &(slot, idx)| {
                eval_candidate_at(&receivers[active[slot]], &rest[idx], attributes, scratch)
            })
            .collect();
        for ((slot, idx), result) in tasks.into_iter().zip(results) {
            let item = result?;
            let energy = item
                .as_ref()
                .map_or([0.0; PERIODS], |(_, r)| period_sums(&r.bands));
            evaluated[slot].insert(idx, (energy, item));
        }

        let mut pending_est = vec![([0.0; PERIODS], [0.0; PERIODS]); active.len()];
        let mut remaining_slots = Vec::new();
        for (slot, &rx) in active.iter().enumerate() {
            if done[slot] {
                continue;
            }
            let skip = already_prefix[slot];
            let sel = &mut layer.receivers[rx];
            for idx in first.max(skip)..certain {
                if let Some((local, received)) = &evaluated[slot][&idx].1 {
                    sel.add(local, received);
                } else {
                    sel.covered += 1;
                }
            }
            let (estimate, variance) = round.estimate(&orders, |idx| {
                if idx < skip {
                    [0.0; PERIODS]
                } else {
                    evaluated[slot][&idx].0
                }
            });
            let answer: [f64; PERIODS] =
                std::array::from_fn(|p| sel.answer_energy()[p] + estimate[p]);
            if sample.converged(&round, variance, answer) {
                commit_slot(
                    slot, rx, layer, &round, &orders, estimate, variance, &evaluated,
                );
                let a = weights[rx];
                let final_ans = layer.receivers[rx].answer_energy();
                for p in 0..PERIODS {
                    fixed_bldg_energy[p] += a * final_ans[p];
                    fixed_bldg_var[p] += a * a * layer.receivers[rx].variance[p];
                }
                done[slot] = true;
            } else {
                pending_est[slot] = (estimate, variance);
                remaining_slots.push(slot);
            }
        }
        if remaining_slots.is_empty() {
            return Ok(());
        }

        // Correlated building-mean convergence + per-receiver total convergence: if the building's
        // published layer Lden is within 0.05 dB AND no remaining wall's total Lden can move by
        // more than 0.05 dB, commit all remaining walls without oversampling inaudible layers.
        let (bldg_rem_est, bldg_rem_var) = round.estimate(&orders, |idx| {
            let mut sum = [0.0; PERIODS];
            for &slot in &remaining_slots {
                if idx < already_prefix[slot] {
                    continue;
                }
                let a = weights[active[slot]];
                let e = evaluated[slot][&idx].0;
                for p in 0..PERIODS {
                    sum[p] += a * e[p];
                }
            }
            sum
        });
        let mut bldg_certain = fixed_bldg_energy;
        let mut bldg_var = fixed_bldg_var;
        for &slot in &remaining_slots {
            let rx = active[slot];
            let a = weights[rx];
            let ans = layer.receivers[rx].answer_energy();
            for p in 0..PERIODS {
                bldg_certain[p] += a * ans[p];
                bldg_var[p] += a * a * layer.receivers[rx].variance[p];
            }
        }
        let bldg_ans: [f64; PERIODS] = std::array::from_fn(|p| bldg_certain[p] + bldg_rem_est[p]);
        let bldg_total_var: [f64; PERIODS] = std::array::from_fn(|p| bldg_var[p] + bldg_rem_var[p]);
        let bldg_ok = sample.converged(&round, bldg_total_var, bldg_ans);
        let walls_total_ok = bldg_ok
            && remaining_slots.iter().all(|&slot| {
                let rx = active[slot];
                let (est, var) = pending_est[slot];
                let sel_ans = layer.receivers[rx].answer_energy();
                let total_rx: [f64; PERIODS] =
                    std::array::from_fn(|p| sel_ans[p] + est[p] + other_energy[rx][p]);
                sample.converged(&round, var, total_rx)
            });
        if walls_total_ok {
            for &slot in &remaining_slots {
                let rx = active[slot];
                let (est, var) = pending_est[slot];
                commit_slot(slot, rx, layer, &round, &orders, est, var, &evaluated);
            }
            return Ok(());
        }
        sample.advance(&round);
    }
}

/// Minimum horizontal distance (m) from `tile` to the receiver box `[low, high]`.
fn tile_box_gap_m(frame: &LocalFrame, tile: TileId, low: [f64; 2], high: [f64; 2]) -> f64 {
    let nw = frame.to_metres(Mercator {
        x: f64::from(tile.x),
        y: f64::from(tile.y),
    });
    let se = frame.to_metres(Mercator {
        x: f64::from(tile.x + 1),
        y: f64::from(tile.y + 1),
    });
    let t_low = [nw[0].min(se[0]), nw[1].min(se[1])];
    let t_high = [nw[0].max(se[0]), nw[1].max(se[1])];
    let gap = |axis: usize| {
        (low[axis] - t_high[axis])
            .max(t_low[axis] - high[axis])
            .max(0.0)
    };
    gap(0).hypot(gap(1))
}

/// Rings needed so every corner of `[low, high]` is covered to `reach_m`.
fn rings_needed_for_box(
    frame: &LocalFrame,
    centre: TileId,
    low: [f64; 2],
    high: [f64; 2],
    reach_m: f64,
) -> u32 {
    let corners = [
        [low[0], low[1]],
        [low[0], high[1]],
        [high[0], low[1]],
        [high[0], high[1]],
    ];
    corners
        .into_iter()
        .map(|corner| rings_needed(frame, centre, corner, reach_m))
        .max()
        .unwrap_or(1)
}

/// Thread-safe cache of decoded display records and parsed pass rates across all receivers.
struct DisplayCache<'a> {
    rings: &'a [OnceLock<RingFiles>],
    records: Mutex<HashMap<(DisplayRef, Layer), serde_json::Value>>,
    passes: Mutex<HashMap<(DisplayRef, Layer), Passes>>,
}

impl<'a> DisplayCache<'a> {
    fn new(rings: &'a [OnceLock<RingFiles>]) -> Self {
        Self {
            rings,
            records: Mutex::new(HashMap::new()),
            passes: Mutex::new(HashMap::new()),
        }
    }

    fn record(&self, display: DisplayRef, layer: Layer) -> Result<serde_json::Value, String> {
        if let Some(cached) = self.records.lock().unwrap().get(&(display, layer)) {
            return Ok(cached.clone());
        }
        let read = self.rings[usize::from(display.ring)]
            .get()
            .ok_or("display of an unread ring")?;
        let bytes = read
            .file(usize::from(display.tile), Kind::Sources)
            .ok_or("display of an absent sources file")?;
        let sources = Sources::parse(bytes).map_err(|e| e.to_string())?;
        let value = display_fields_of(&sources, display.attribute, layer)?;
        self.records
            .lock()
            .unwrap()
            .insert((display, layer), value.clone());
        Ok(value)
    }

    fn passes(&self, group: &Group) -> Result<Passes, String> {
        let key = (group.display, group.layer);
        if let Some(cached) = self.passes.lock().unwrap().get(&key) {
            return Ok(*cached);
        }
        let record = self.record(group.display, group.layer)?;
        let parsed = Passes::read(group.layer, &record);
        self.passes.lock().unwrap().insert(key, parsed);
        Ok(parsed)
    }
}

/// Builds ring 1 around `centre` reusing every already-read file from `click_ring1` whose kind
/// was requested identically in both frames.
fn anchor_ring1(
    release: &Release,
    click_frame: &LocalFrame,
    click_ring1: &RingFiles,
    anchor_frame: &LocalFrame,
    anchor_centre: TileId,
) -> Result<(RingFiles, usize, u64, f64), String> {
    let tiles = [anchor_centre.ring(0), anchor_centre.ring(1)].concat();
    let kinds = vec![
        Kind::Terrain,
        Kind::Obstacles,
        Kind::Sources,
        Kind::Aircraft,
        Kind::AircraftFar,
        Kind::AircraftRolls,
    ];
    let want_anchor = |tile: TileId, kind: Kind| match kind {
        Kind::Aircraft => reads_fine_boxes(anchor_frame, tile),
        Kind::AircraftFar => !reads_fine_boxes(anchor_frame, tile),
        _ => true,
    };
    let had_in_click = |tile: TileId, kind: Kind| -> Option<Option<&[u8]>> {
        let idx = click_ring1.tiles.iter().position(|&t| t == tile)?;
        let click_wanted = match kind {
            Kind::Aircraft => reads_fine_boxes(click_frame, tile),
            Kind::AircraftFar => !reads_fine_boxes(click_frame, tile),
            _ => true,
        };
        if !click_wanted {
            return None;
        }
        Some(click_ring1.file(idx, kind))
    };

    let mut missing_requests = Vec::new();
    for &tile in &tiles {
        for &kind in &kinds {
            if want_anchor(tile, kind) && had_in_click(tile, kind).is_none() {
                missing_requests.push((tile, kind));
            }
        }
    }
    let started = std::time::Instant::now();
    let fetched = if missing_requests.is_empty() {
        Vec::new()
    } else {
        tiles::square::read_tiles(&release.year_root, &missing_requests)?
    };
    let extra_seconds = started.elapsed().as_secs_f64();
    let mut fetched_iter = fetched.into_iter();
    let mut extra_reads = 0usize;
    let mut extra_bytes = 0u64;
    let mut files = Vec::with_capacity(tiles.len() * kinds.len());
    for &tile in &tiles {
        for &kind in &kinds {
            if !want_anchor(tile, kind) {
                files.push(None);
            } else if let Some(existing) = had_in_click(tile, kind) {
                files.push(existing.map(|b| b.to_vec()));
            } else {
                let bytes = fetched_iter.next().expect("one read per missing tile");
                if let Some(b) = &bytes {
                    extra_reads += 1;
                    extra_bytes += b.len() as u64;
                }
                files.push(bytes);
            }
        }
    }
    let total_bytes = files.iter().flatten().map(|f| f.len() as u64).sum();
    let total_count = files.iter().filter(|f| f.is_some()).count();
    Ok((
        RingFiles {
            tiles,
            kinds,
            files,
            bytes: total_bytes,
            tile_count: total_count,
            read_seconds: extra_seconds,
        },
        extra_reads,
        extra_bytes,
        extra_seconds,
    ))
}

/// Answers an indoor building click as the wall-length-weighted mean of every exposed façade
/// receiver, anchored strictly to the physical exterior.
#[allow(clippy::too_many_arguments)]
pub(crate) fn answer_building(
    release: &Release,
    (lat, lon): (f64, f64),
    click_frame: LocalFrame,
    click_ring1: &RingFiles,
    click_footprint: Footprint,
    options: &Options,
    (mut reads, mut bytes, mut read_seconds, started): (usize, u64, f64, std::time::Instant),
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<(), String> {
    let click_origin = Mercator::from_degrees(lat, lon);
    let Some((anchor, exterior_seed)) = exterior_anchor_and_seed(&click_frame, &click_footprint)
    else {
        let mut ground = Ground::new(
            click_frame,
            TileId::containing(click_origin),
            1,
            Some(release.year_root.clone()),
        );
        let mut obstacles = Scene::new(click_frame);
        let mut ring_obs = Vec::new();
        for (i, &tile) in click_ring1.tiles.iter().enumerate() {
            let t = click_ring1
                .file(i, Kind::Terrain)
                .map(Terrain::parse)
                .transpose()
                .map_err(|e| e.to_string())?;
            ground.insert(tile, t);
            let o = click_ring1
                .file(i, Kind::Obstacles)
                .map(Obstacles::parse)
                .transpose()
                .map_err(|e| e.to_string())?;
            ring_obs.push((tile, o));
        }
        obstacles.insert_all(ring_obs);
        let surr = match &options.surroundings {
            Some(archives) => surroundings::compute(&click_frame, &obstacles, None, archives)?,
            None => None,
        };
        let selections: Vec<LayerSelection> = Layer::ALL
            .iter()
            .map(|&layer| LayerSelection::new(layer))
            .collect();
        let unmodelled = tiles::unmodelled::query_file(&release.unmodelled_path, lat, lon)?.sites;
        return empty_answer(
            lat,
            lon,
            click_frame,
            &ground,
            BuildingClick {
                footprint_id: click_footprint.id,
                height_m: click_footprint.height_m,
                receivers: 0,
            },
            &selections,
            &unmodelled,
            surr,
            (reads, bytes, read_seconds, started),
            emit,
        );
    };

    let frame = LocalFrame::at(anchor);
    let centre = TileId::containing(anchor);
    let (anchor_lat, anchor_lon) = anchor.to_degrees();

    let weather_started = std::time::Instant::now();
    let weather = physics::weather::read_place(&release.weather_path, anchor_lat, anchor_lon)?;
    read_seconds += weather_started.elapsed().as_secs_f64();
    let unmodelled_started = std::time::Instant::now();
    let unmodelled_query =
        tiles::unmodelled::query_file(&release.unmodelled_path, anchor_lat, anchor_lon)?;
    let unmodelled = unmodelled_query.sites;
    read_seconds += unmodelled_started.elapsed().as_secs_f64();

    let (ring1_files, extra_reads, extra_bytes, extra_read_s) =
        anchor_ring1(release, &click_frame, click_ring1, &frame, centre)?;
    reads += extra_reads;
    bytes += extra_bytes;
    read_seconds += extra_read_s;

    let most_ground_rings = rings_needed(&frame, centre, [0.0, 0.0], GROUND_REACH_M) + 2;
    let most_aircraft_rings = rings_needed(&frame, centre, [0.0, 0.0], AIRCRAFT_REACH_M) + 2;
    let rings: Vec<OnceLock<RingFiles>> = (0..=most_ground_rings.max(most_aircraft_rings))
        .map(|_| OnceLock::new())
        .collect();
    let _ = rings[1].set(ring1_files);

    let mut ground = Ground::new(
        frame,
        centre,
        most_ground_rings,
        Some(release.year_root.clone()),
    );
    let mut obstacles = Scene::new(frame);
    let mut roll_atmospheres: HashMap<tiles::square::Square, PlaceAtmosphere> = HashMap::new();
    let mut rolls_read = Vec::new();
    let mut attributes = Attributes::default();
    let (mut candidate_seconds, mut evaluate_seconds) = (0.0f64, 0.0f64);

    // Parse ring 1 into the exterior-anchored scene.
    let candidates_started = std::time::Instant::now();
    let (ring1_sources, ring1_aircraft_tiles) = parse_ring_into_scene(
        release,
        rings[1].get().expect("ring 1 set"),
        true,
        true,
        &mut ground,
        &mut obstacles,
        &mut roll_atmospheres,
        &mut rolls_read,
    )?;
    let mut terrain_rings = 1u32;

    let click_in_anchor = frame.to_metres(click_origin);
    let footprint = obstacles
        .enclosing_building(click_in_anchor)?
        .ok_or("building disappeared after exterior re-anchoring")?;
    let facade_receivers: Vec<FacadeReceiver> = obstacles.facade_receivers(&footprint)?;
    let building_click = BuildingClick {
        footprint_id: footprint.id,
        height_m: footprint.height_m,
        receivers: facade_receivers.len(),
    };
    if facade_receivers.is_empty() {
        let surr = match &options.surroundings {
            Some(archives) => {
                surroundings::compute(&frame, &obstacles, Some(&footprint), archives)?
            }
            None => None,
        };
        let selections: Vec<LayerSelection> = Layer::ALL
            .iter()
            .map(|&layer| LayerSelection::new(layer))
            .collect();
        return empty_answer(
            lat,
            lon,
            frame,
            &ground,
            building_click,
            &selections,
            &unmodelled,
            surr,
            (reads, bytes, read_seconds, started),
            emit,
        );
    }

    let (mut rx_low, mut rx_high) = (facade_receivers[0].position, facade_receivers[0].position);
    for r in &facade_receivers {
        for axis in 0..2 {
            rx_low[axis] = rx_low[axis].min(r.position[axis]);
            rx_high[axis] = rx_high[axis].max(r.position[axis]);
        }
    }
    obstacles.prepare_reflection_coverage(rx_low, rx_high)?;
    let walls: Vec<Wall> = facade_receivers
        .iter()
        .enumerate()
        .map(|(index, r)| -> Result<Wall, String> {
            Ok(Wall {
                facade: Facade {
                    position: r.position,
                    outward_bearing_deg: r.outward_bearing_deg,
                    index,
                    altitude_m: ground.at(r.position)?.height_m + RECEIVER_HEIGHT_M,
                    reflection_db: obstacles.reflection_db(r.position, Some(footprint.id))?,
                },
                weight_m: r.segment_m,
            })
        })
        .collect::<Result<_, _>>()?;
    let total_weight_m: f64 = walls.iter().map(|w| w.weight_m).sum();
    let max_reflection = walls
        .iter()
        .map(|w| w.facade.reflection_db)
        .fold(0.0, f64::max);
    let building_gain = receiver_bound(
        weather.favourable.maximum(),
        max_reflection,
        weather.alpha_db_per_km,
    );
    let rx_radius = walls
        .iter()
        .map(|w| w.facade.position[0].hypot(w.facade.position[1]))
        .fold(0.0, f64::max);
    let ground_rings = rings_needed_for_box(&frame, centre, rx_low, rx_high, GROUND_REACH_M)
        .min(most_ground_rings);
    let aircraft_rings = rings_needed_for_box(&frame, centre, rx_low, rx_high, AIRCRAFT_REACH_M)
        .min(most_aircraft_rings);
    let horizon_rings = rings_needed_for_box(&frame, centre, rx_low, rx_high, TERRAIN_REACH_M)
        .min(most_ground_rings);

    let mut shared_layers: Vec<SharedLayer> = Layer::ALL
        .iter()
        .map(|&layer| SharedLayer::new(layer, walls.len()))
        .collect();
    let mut kept_source_candidates: Vec<Candidate> = Vec::new();
    let collect_ring = |ring: u32,
                        ring_sources: Vec<(usize, TileId, Sources<'_>)>,
                        attributes: &mut Attributes,
                        shared_layers: &mut [SharedLayer],
                        obstacles: &Scene<'_>,
                        kept: &mut Vec<Candidate>|
     -> Result<(), String> {
        // Refresh loaded exteriors each ring so ring-2+ siblings of a multi-part record are seen.
        let own_parts = obstacles.building_parts(footprint.id).into_vec();
        let collected: Vec<Result<TileCandidates, String>> = ring_sources
            .par_iter()
            .map(|(tile_index, tile, sources)| {
                collect_for_box(
                    sources,
                    *tile,
                    (ring as u16, *tile_index as u16),
                    &frame,
                    (rx_low, rx_high),
                    GROUND_REACH_M,
                    &building_gain,
                )
            })
            .collect();
        for result in collected {
            let (tile_attributes, candidates) = result?;
            let list = attributes.push(tile_attributes);
            for mut candidate in candidates {
                candidate.attribute.list = list;
                let source = &attributes[candidate.attribute];
                if source.home_plant
                    && source.footprint_id == footprint.id
                    && obstacles.footprint_owns_point_among(
                        &own_parts,
                        &footprint,
                        candidate.ends_m[0],
                    )
                {
                    continue;
                }
                shared_layers[candidate.layer as usize].candidates_seen += 1;
                if !options.source.is_empty() && options.source.contains(&candidate.group_key) {
                    kept.push(candidate.clone());
                }
                shared_layers[candidate.layer as usize]
                    .pending
                    .push(candidate);
            }
        }
        Ok(())
    };
    collect_ring(
        1,
        ring1_sources,
        &mut attributes,
        &mut shared_layers,
        &obstacles,
        &mut kept_source_candidates,
    )?;
    candidate_seconds += candidates_started.elapsed().as_secs_f64();

    // Aircraft events at canonical exterior anchor.
    let (aircraft_events, event_reads, event_bytes) =
        crate::aircraft::events::events_at(&release.year_root, anchor)?;
    reads += event_reads;
    bytes += event_bytes;

    // Terrain up to horizon reach, then build exact normal horizons for every exposed receiver.
    let eval_start_1 = std::time::Instant::now();
    if horizon_rings > terrain_rings {
        let tiles = ((terrain_rings + 1)..=horizon_rings)
            .flat_map(|r| centre.ring(r))
            .collect();
        let terrain = RingFiles::read(release, tiles, vec![Kind::Terrain], |_, _| true)?;
        let parsed: Vec<_> = (0..terrain.tiles.len())
            .into_par_iter()
            .map(|index| {
                terrain
                    .file(index, Kind::Terrain)
                    .map(Terrain::parse)
                    .transpose()
                    .map_err(|error| error.to_string())
            })
            .collect();
        for (&tile, parsed) in terrain.tiles.iter().zip(parsed) {
            ground.insert(tile, parsed?);
        }
        reads += terrain.tile_count;
        bytes += terrain.bytes;
        read_seconds += terrain.read_seconds;
        evaluate_seconds -= terrain.read_seconds;
        terrain_rings = horizon_rings;
    }
    let horizons: Vec<Horizons> = walls
        .par_iter()
        .map(|wall| {
            Horizons::build(
                &ground,
                &obstacles,
                wall.facade.position,
                wall.facade.altitude_m,
                0,
            )
        })
        .collect::<Result<_, _>>()?;

    let anchor_altitude_m = ground.at([0.0, 0.0])?.height_m + RECEIVER_HEIGHT_M;
    let anchor_horizons = Horizons::build(
        &ground,
        &obstacles,
        [0.0, 0.0],
        anchor_altitude_m,
        footprint.id,
    )?;
    let anchor_ac_rx = AircraftReceiver {
        position: [0.0, 0.0],
        altitude_m: anchor_altitude_m,
    };
    let ac_receivers: Vec<AircraftReceiver> = walls
        .iter()
        .map(|w| AircraftReceiver {
            position: w.facade.position,
            altitude_m: w.facade.altitude_m,
        })
        .collect();
    let mut anchor_flights = FlightTotals::default().in_atmosphere(&weather.alpha_db_per_km);
    let mut flight_energy_per_rx = vec![[0.0; PERIODS]; walls.len()];
    let mut flight_passes_per_rx = vec![FlightPasses::default(); walls.len()];
    let mut flight_kinds_per_rx = vec![[0.0; FLIGHT_KINDS]; walls.len()];

    let total_rings = ground_rings.max(aircraft_rings);
    let mut ring1_ac = Some(ring1_aircraft_tiles);
    let mut ring = 0u32;
    while ring < total_rings {
        ring += 1;
        let eval_started = if ring == 1 {
            eval_start_1
        } else {
            let tiles = centre.ring(ring);
            let reads_ground = ring <= ground_rings;
            let reads_terrain = reads_ground && ring > terrain_rings;
            let mut kinds = Vec::new();
            if reads_terrain {
                kinds.push(Kind::Terrain);
            }
            if reads_ground {
                kinds.extend([Kind::Obstacles, Kind::Sources]);
            }
            if ring <= aircraft_rings {
                kinds.extend([Kind::Aircraft, Kind::AircraftFar, Kind::AircraftRolls]);
            }
            let fine = |tile: TileId| reads_fine_boxes(&frame, tile);
            let cell = &rings[ring as usize];
            let _ = cell.set(RingFiles::read(
                release,
                tiles,
                kinds,
                |tile, kind| match kind {
                    Kind::Sources => {
                        tile_box_gap_m(&frame, tile, rx_low, rx_high) <= GROUND_REACH_M + 1.0
                    }
                    Kind::Aircraft => fine(tile),
                    Kind::AircraftFar => {
                        !fine(tile)
                            && tile_box_gap_m(&frame, tile, rx_low, rx_high)
                                <= AIRCRAFT_REACH_M + 1.0
                    }
                    Kind::AircraftRolls => {
                        tile_box_gap_m(&frame, tile, rx_low, rx_high) <= ROLL_REACH_M + 1.0
                    }
                    _ => true,
                },
            )?);
            let read = cell.get().expect("ring just read");
            reads += read.tile_count;
            bytes += read.bytes;
            read_seconds += read.read_seconds;
            let c_started = std::time::Instant::now();
            let (ring_sources, ring_ac) = parse_ring_into_scene(
                release,
                read,
                reads_terrain,
                reads_ground,
                &mut ground,
                &mut obstacles,
                &mut roll_atmospheres,
                &mut rolls_read,
            )?;
            if reads_terrain {
                terrain_rings = ring;
            }
            collect_ring(
                ring,
                ring_sources,
                &mut attributes,
                &mut shared_layers,
                &obstacles,
                &mut kept_source_candidates,
            )?;
            ring1_ac = Some(ring_ac);
            candidate_seconds += c_started.elapsed().as_secs_f64();
            std::time::Instant::now()
        };

        // Evaluate exact per-receiver aircraft energies & passes sharing box decoding across walls,
        // plus one canonical top-10 flight search at the building anchor.
        let ring_ac_tiles = ring1_ac.take().unwrap_or_default();
        let evaluate_rolls = ring >= ground_rings && !rolls_read.is_empty();
        let rolls_slice = if evaluate_rolls {
            std::mem::take(&mut rolls_read)
        } else {
            Vec::new()
        };
        let box_results = ring_aircraft_building(
            &ring_ac_tiles,
            &frame,
            &ac_receivers,
            &horizons,
            (anchor_ac_rx, &anchor_horizons),
            &mut anchor_flights,
        );
        let roll_results: Vec<RollSums> = if evaluate_rolls {
            (0..walls.len())
                .into_par_iter()
                .map(|rx| roll_sums(&rolls_slice, &frame, ac_receivers[rx], &horizons[rx]))
                .collect()
        } else {
            vec![RollSums::default(); walls.len()]
        };
        let ac_layer = &mut shared_layers[Layer::Aircraft as usize];
        for (rx, (rf, rr)) in box_results.into_iter().zip(roll_results).enumerate() {
            for ((ac_e, fl_e), (box_e, roll_e)) in ac_layer.receivers[rx]
                .energy
                .iter_mut()
                .zip(flight_energy_per_rx[rx].iter_mut())
                .zip(rf.energy.into_iter().zip(rr.energy))
            {
                let heard = box_e + roll_e;
                *ac_e += heard;
                *fl_e += heard;
            }
            flight_passes_per_rx[rx].add(&rf.passes);
            flight_passes_per_rx[rx].add(&rr.passes);
            for (kind, (boxes, rolls)) in flight_kinds_per_rx[rx]
                .iter_mut()
                .zip(rf.kinds.into_iter().zip(rr.kinds))
            {
                *kind += boxes + rolls;
            }
            let count = rf.heard + rr.heard;
            ac_layer.receivers[rx].evaluated += count;
            ac_layer.receivers[rx].covered += count;
        }
        // Track aircraft boxes count once (per receiver max for stats display).
        ac_layer.candidates_seen = ac_layer
            .receivers
            .iter()
            .map(|r| r.covered)
            .max()
            .unwrap_or(0);

        let receivers: Vec<Receiver<'_, '_>> = walls
            .iter()
            .map(|wall| Receiver {
                ground: &ground,
                obstacles: &obstacles,
                position: wall.facade.position,
                altitude_m: wall.facade.altitude_m,
                weather,
                reflection_db: wall.facade.reflection_db,
                own_footprint: 0,
            })
            .collect();

        // Evaluate asked source pieces with certainty at all receivers so every wall's energy for
        // that source is exact and the loudest wall is unambiguous.
        if !options.source.is_empty() {
            for layer in &mut shared_layers {
                let (asked, rest): (Vec<Candidate>, Vec<Candidate>) =
                    std::mem::take(&mut layer.pending)
                        .into_iter()
                        .partition(|c| options.source.contains(&c.group_key));
                layer.pending = rest;
                if asked.is_empty() {
                    continue;
                }
                let tasks: Vec<(usize, usize)> = (0..walls.len())
                    .flat_map(|rx| (0..asked.len()).map(move |ci| (rx, ci)))
                    .collect();
                let evals: Vec<Result<Option<(Candidate, Received)>, String>> = tasks
                    .par_iter()
                    .map_init(Scratch::default, |scratch, &(rx, ci)| {
                        eval_candidate_at(&receivers[rx], &asked[ci], &attributes, scratch)
                    })
                    .collect();
                for ((rx, _), res) in tasks.into_iter().zip(evals) {
                    if let Some((local, received)) = res? {
                        layer.receivers[rx].add(&local, &received);
                    } else {
                        layer.receivers[rx].covered += 1;
                    }
                }
            }
        }

        select_building(
            &mut shared_layers,
            &receivers,
            &walls,
            total_weight_m,
            &attributes,
            options.exact,
            exterior_seed ^ u64::from(ring),
        )?;
        evaluate_seconds += eval_started.elapsed().as_secs_f64();

        let last_ring = ring == total_rings;
        let cache = DisplayCache::new(&rings);

        // Opened-row segments and rays evaluated at the single wall where the asked source is loudest.
        let (pieces, arrival) = if last_ring && !options.source.is_empty() {
            let best_rx = (0..walls.len())
                .max_by(|&a, &b| {
                    let sum_lden = |rx: usize| -> f64 {
                        let mut e = [0.0; PERIODS];
                        for layer in &shared_layers {
                            for &key in &options.source {
                                if let Some(c) = layer.receivers[rx].contributors.get(&key) {
                                    for (total, &val) in e.iter_mut().zip(&c.energy) {
                                        *total += val;
                                    }
                                }
                            }
                        }
                        lden_energy(&e)
                    };
                    sum_lden(a).total_cmp(&sum_lden(b)).then(b.cmp(&a))
                })
                .unwrap_or(0);
            let mut single: Vec<LayerSelection> = Layer::ALL
                .iter()
                .map(|&layer| LayerSelection::new(layer))
                .collect();
            let mut kept_for_wall = Vec::new();
            for candidate in &kept_source_candidates {
                let mut local = candidate.clone();
                if local.distance_from(walls[best_rx].facade.position) <= GROUND_REACH_M {
                    local.distance_m = local.distance_from(walls[best_rx].facade.position);
                    kept_for_wall.push(local);
                }
            }
            for candidate in kept_for_wall {
                single[candidate.layer as usize].pending.push(candidate);
            }
            for sel in &mut single {
                let asked = std::mem::take(&mut sel.pending);
                if !asked.is_empty() {
                    sel.evaluate_kept(asked, &receivers[best_rx], &attributes)?;
                }
            }
            let (pieces, mut arrival) =
                list_source(&mut single, &receivers[best_rx], &attributes, options.piece)?;
            arrival.facade = Some(walls[best_rx].facade);
            (pieces, Some(arrival))
        } else {
            (Vec::new(), None)
        };

        // Wall-length-weighted layer energies and bounds.
        let mut layers: Vec<LayerAnswer> = shared_layers
            .iter()
            .map(|layer| {
                let pb = layer.pending_bound();
                let mut energy = [0.0; PERIODS];
                let mut omitted = [0.0; PERIODS];
                let mut eval_sum = 0usize;
                for (rx, sel) in layer.receivers.iter().enumerate() {
                    let alpha = walls[rx].weight_m / total_weight_m;
                    let ans = sel.answer_energy();
                    for p in 0..PERIODS {
                        energy[p] += alpha * ans[p];
                        omitted[p] += alpha
                            * (pb[p] + layer.omitted_carry[rx][p] + 2.0 * sel.variance[p].sqrt());
                    }
                    eval_sum += sel.evaluated;
                }
                LayerAnswer {
                    layer: layer.layer,
                    energy,
                    omitted_bound: omitted,
                    evaluated: eval_sum / walls.len().max(1),
                    candidates: layer.candidates_seen,
                    nden_sone: None,
                    share: None,
                    unlisted: None,
                    unlisted_sources: 0,
                }
            })
            .collect();

        let mut listed_flights = anchor_flights.loudest();

        let (percentiles, loudness, rows, rest_share, aircraft_kinds, surroundings_out) =
            if !last_ring {
                let merged = merge_contributors(&shared_layers, &walls, total_weight_m, None);
                let (heard, quiet): (Vec<_>, Vec<_>) = merged.iter().partition(|c| listed(c));
                let ranked = ranked_contributors(heard, |c| lden_energy(&c.energy));
                let shown = ranked.len().min(CONTRIBUTORS_SHOWN);
                set_unlisted(&mut layers, ranked[shown..].iter().copied().chain(quiet));
                let rows = ranked[..shown]
                    .iter()
                    .map(|&c| Row::of(c.clone()))
                    .collect();
                (None, None, rows, None, None, None)
            } else {
                let per_rx = compute_per_receiver_final(
                    &shared_layers,
                    &walls,
                    &listed_flights,
                    &flight_energy_per_rx,
                    &flight_passes_per_rx,
                    &weather,
                    &cache,
                )?;
                // Aggregate loudness (sone mean), percentiles (length-weighted distribution mixture)
                // and per-layer Nden (length-weighted sone mean).
                let mut mean_sone = [0.0; PERIODS];
                let mut nden_sone = 0.0;
                let mut mix =
                    std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
                let mut layer_nden_sum = [0.0; 6];
                let mut layer_heard = [false; 6];
                let mut total_sone_weight = 0.0;
                let mut ac_sone_share_num = 0.0;
                let mut rest_sone_share_num = 0.0;
                let mut group_sone_share_num: HashMap<u64, f64> = HashMap::new();

                for (rx, res) in per_rx.iter().enumerate() {
                    let alpha = walls[rx].weight_m / total_weight_m;
                    let w_sone = walls[rx].weight_m * res.loudness.nden_sone;
                    total_sone_weight += w_sone;
                    nden_sone += alpha * res.loudness.nden_sone;
                    for p in 0..PERIODS {
                        mean_sone[p] += alpha * res.loudness.mean_sone[p];
                        mix[p].add_scaled(&res.distributions[p], alpha);
                    }
                    for &(layer, opt_nden) in &res.layer_ndens {
                        if let Some(val) = opt_nden {
                            layer_heard[layer as usize] = true;
                            layer_nden_sum[layer as usize] += alpha * val;
                        }
                    }
                    ac_sone_share_num += w_sone * res.aircraft_share;
                    rest_sone_share_num += w_sone * res.rest_share;
                    for &(key, share) in &res.group_shares {
                        *group_sone_share_num.entry(key).or_default() += w_sone * share;
                    }
                }
                let norm = |num: f64| {
                    if total_sone_weight > 0.0 {
                        num / total_sone_weight
                    } else {
                        0.0
                    }
                };
                let group_shares: HashMap<u64, f64> = group_sone_share_num
                    .into_iter()
                    .map(|(k, v)| (k, norm(v)))
                    .collect();

                let merged =
                    merge_contributors(&shared_layers, &walls, total_weight_m, Some(&group_shares));
                let (heard, quiet): (Vec<_>, Vec<_>) = merged.iter().partition(|c| listed(c));
                let quiet_share: f64 = quiet.iter().filter_map(|c| c.share).sum();
                let fields_fn = |g: &Group| cache.record(g.display, g.layer);
                let (mut rows, displays) = crate::rows::heard_rows(heard, &fields_fn)?;
                // Rank rows and parts by aggregated building loudness share BEFORE cutting to 30.
                let shares_vec: Vec<f64> = rows
                    .iter()
                    .flat_map(|row| row.parts.iter().map(|p| p.share.unwrap_or(0.0)))
                    .collect();
                crate::rows::rank_by_share(&mut rows, &shares_vec);
                let shown = rows.len().min(CONTRIBUTORS_SHOWN);
                let unlisted = rows[shown..].iter().flat_map(|row| row.parts.iter());
                set_unlisted(&mut layers, unlisted.chain(quiet.iter().copied()));
                let unlisted_share: f64 = rows[shown..].iter().filter_map(|row| row.share).sum();
                let rest_share = norm(rest_sone_share_num) + quiet_share + unlisted_share;
                rows.truncate(shown);

                // Score each shown row's own Nden as length-weighted mean across all receivers, and
                // populate `heard` pass rates at each part's nearest wall.
                score_building_rows(
                    &mut rows,
                    &displays,
                    &shared_layers,
                    &walls,
                    total_weight_m,
                    &per_rx,
                );

                if let Some(layer) = layers.iter_mut().find(|l| l.layer == Layer::Aircraft) {
                    layer.share = Some(norm(ac_sone_share_num));
                }
                for layer in &mut layers {
                    if layer_heard[layer.layer as usize] {
                        layer.nden_sone = Some(layer_nden_sum[layer.layer as usize]);
                    }
                }
                let keys: Vec<u64> = if !options.source.is_empty() {
                    Vec::new()
                } else {
                    rows.iter()
                        .flat_map(|row| row.parts.iter().map(|part| part.group_key))
                        .collect()
                };
                let read: Vec<&RingFiles> = rings.iter().filter_map(OnceLock::get).collect();
                let lines = whole_lines(
                    &read,
                    &frame,
                    &keys,
                    [0.0, 0.0],
                    GROUND_REACH_M + rx_radius,
                    Some((&footprint, &obstacles)),
                )?;
                let parts = rows.iter_mut().flat_map(|row| row.parts.iter_mut());
                for (part, lines) in parts.zip(lines) {
                    part.lines = lines;
                }

                // Weighted aircraft kinds across receivers.
                let mut kinds_avg = [0.0; 5];
                for (rx, wall) in walls.iter().enumerate() {
                    let alpha = wall.weight_m / total_weight_m;
                    let ac_total =
                        shared_layers[Layer::Aircraft as usize].receivers[rx].answer_energy();
                    let airport_ground: [f64; PERIODS] = std::array::from_fn(|p| {
                        (ac_total[p] - flight_energy_per_rx[rx][p]).max(0.0)
                    });
                    for k in 0..FLIGHT_KINDS {
                        kinds_avg[k] += alpha * flight_kinds_per_rx[rx][k];
                    }
                    kinds_avg[4] += alpha * lden_energy(&airport_ground);
                }

                if options.source.is_empty() {
                    let track_started = std::time::Instant::now();
                    let (track_files, track_bytes) = crate::aircraft::tracks::attach(
                        &release.year_root,
                        &mut listed_flights,
                        [anchor_lat, anchor_lon],
                    )?;
                    reads += track_files;
                    bytes += track_bytes;
                    read_seconds += track_started.elapsed().as_secs_f64();
                }

                let surr = match &options.surroundings {
                    Some(archives) => {
                        surroundings::compute(&frame, &obstacles, Some(&footprint), archives)?
                    }
                    None => None,
                };
                (
                    Some(Percentiles::of(&mix)),
                    Some(Loudness {
                        mean_sone,
                        nden_sone,
                    }),
                    rows,
                    Some(rest_share),
                    Some(kinds_avg),
                    surr,
                )
            };

        let display_record = |display: DisplayRef, layer: Layer| cache.record(display, layer);
        let (fine_tiles, fine_bytes) = ground.fine_read();
        let update = Update {
            partial: !last_ring,
            percentiles,
            loudness,
            rest_share,
            aircraft_kinds,
            aircraft_events: Some(aircraft_events),
            lat,
            lon,
            frame,
            receiver_altitude_m: anchor_altitude_m,
            reflection_db: 0.0,
            weather: last_ring.then_some(weather),
            building: Some(building_click),
            surroundings: surroundings_out,
            layers,
            rows,
            flights: listed_flights,
            unmodelled: &unmodelled,
            pieces,
            arrival,
            statistics: Statistics {
                rings_read: ring,
                reads: reads + fine_tiles as usize,
                bytes: bytes + fine_bytes,
                read_seconds,
                candidate_seconds,
                evaluate_seconds,
                elapsed_seconds: started.elapsed().as_secs_f64(),
            },
            display_record: &display_record,
        };
        emit(&update)?;
    }
    Ok(())
}

/// Parses one ring's tiles into `ground`, `obstacles`, `rolls_read` and returns its sources and
/// aircraft tiles.
#[allow(clippy::too_many_arguments)]
fn parse_ring_into_scene<'a>(
    release: &Release,
    read: &'a RingFiles,
    reads_terrain: bool,
    reads_ground: bool,
    ground: &mut Ground,
    obstacles: &mut Scene<'a>,
    roll_atmospheres: &mut HashMap<tiles::square::Square, PlaceAtmosphere>,
    rolls_read: &mut Vec<crate::aircraft::rolls::HeardPath>,
) -> Result<ParsedRing<'a>, String> {
    type Parsed<'a> = (
        Option<Terrain>,
        Option<Obstacles<'a>>,
        Option<Sources<'a>>,
        [Option<Aircraft<'a>>; 2],
        Option<Vec<tiles::aircraft_rolls::Roll>>,
    );
    let parsed: Vec<Result<Parsed<'a>, String>> = (0..read.tiles.len())
        .into_par_iter()
        .map(|index| {
            let terrain = read
                .file(index, Kind::Terrain)
                .map(Terrain::parse)
                .transpose();
            let tile_obs = read
                .file(index, Kind::Obstacles)
                .map(Obstacles::parse)
                .transpose();
            let sources = read
                .file(index, Kind::Sources)
                .map(Sources::parse)
                .transpose();
            let [fine, far] = [Kind::Aircraft, Kind::AircraftFar].map(|kind| {
                read.file(index, kind)
                    .map(Aircraft::parse)
                    .transpose()
                    .map_err(|e| e.to_string())
            });
            let rolls = read
                .file(index, Kind::AircraftRolls)
                .map(tiles::aircraft_rolls::parse)
                .transpose();
            Ok((
                terrain.map_err(|e| e.to_string())?,
                tile_obs.map_err(|e| e.to_string())?,
                sources.map_err(|e| e.to_string())?,
                [fine?, far?],
                rolls.map_err(|e| e.to_string())?,
            ))
        })
        .collect();
    let mut ring_sources = Vec::new();
    let mut ring_obstacles = Vec::new();
    let mut ring_aircraft_tiles = Vec::new();
    for (index, (&tile, parsed)) in read.tiles.iter().zip(parsed).enumerate() {
        let (terrain, tile_obstacles, sources, [fine, far], rolls) = parsed?;
        if reads_terrain {
            ground.insert(tile, terrain);
        }
        if reads_ground {
            ring_obstacles.push((tile, tile_obstacles));
        }
        if let Some(sources) = sources {
            ring_sources.push((index, tile, sources));
        }
        if let Some(heard) = fine.or(far) {
            ring_aircraft_tiles.push(RingTile { tile, heard });
        }
        if let Some(rolls) = rolls {
            let square = tiles::square::Square::of(tile);
            let place = match roll_atmospheres.entry(square) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(slot) => {
                    let (lat, lon) = square.middle_tile().centre().to_degrees();
                    let weather = physics::weather::read_place(&release.weather_path, lat, lon)?;
                    slot.insert(PlaceAtmosphere::new(&weather.alpha_db_per_km))
                }
            };
            rolls_read.extend(prepare_rolls(tile, &rolls, place));
        }
    }
    obstacles.insert_all(ring_obstacles);
    Ok((ring_sources, ring_aircraft_tiles))
}

struct PerReceiverFinal {
    loudness: Loudness,
    distributions: [Distribution; PERIODS],
    layer_ndens: Vec<(Layer, Option<f64>)>,
    layer_curves: Vec<(Layer, [crate::loudness::Curve; PERIODS])>,
    group_shares: Vec<(u64, f64)>,
    aircraft_share: f64,
    rest_share: f64,
}

fn compute_per_receiver_final(
    shared_layers: &[SharedLayer],
    walls: &[Wall],
    listed_flights: &[crate::aircraft::flights::LoudFlight],
    flight_energy_per_rx: &[[f64; PERIODS]],
    flight_passes_per_rx: &[FlightPasses],
    weather: &PlaceWeather,
    cache: &DisplayCache<'_>,
) -> Result<Vec<PerReceiverFinal>, String> {
    let rates = place_rates_db_per_m(&weather.alpha_db_per_km);
    let flight_spectrum_db =
        crate::aircraft::flights::heard_spectrum_energy(listed_flights, &rates)
            .map(|v| 10.0 * v.log10());
    (0..walls.len())
        .into_par_iter()
        .map(|rx| -> Result<PerReceiverFinal, String> {
            // Borrow this receiver's 6 LayerSelections via lightweight clones of their metadata.
            let rx_sels: Vec<&LayerSelection> =
                shared_layers.iter().map(|l| &l.receivers[rx]).collect();
            let flight_lines = Line::flight_passes(&flight_passes_per_rx[rx]);
            let passes_fn = |g: &Group| cache.passes(g);
            // Temporary slice view: place_loudness & click_lines expect `&[LayerSelection]`.
            let owned_sels: Vec<LayerSelection> = rx_sels
                .iter()
                .map(|s| LayerSelection {
                    layer: s.layer,
                    pending: Vec::new(),
                    energy: s.energy,
                    estimate: s.estimate,
                    variance: s.variance,
                    evaluated: s.evaluated,
                    covered: s.covered,
                    contributors: s.contributors.clone(),
                    pieces: Vec::new(),
                    spectrum: s.spectrum,
                })
                .collect();
            let (lines, steady) = click_lines(&owned_sels, &flight_lines, &passes_fn)?;
            let flight_sound = FlightSound {
                energy: flight_energy_per_rx[rx],
                spectrum_db: Some(flight_spectrum_db),
            };
            let sounds = layer_sounds(&owned_sels);
            let place_curves = curves(&sounds, &flight_sound);
            let own_layer_curves = layer_curves(&sounds, &flight_sound);
            let mut groups: Vec<Group> = owned_sels
                .iter()
                .flat_map(|s| s.contributors.values())
                .map(Contributor::group)
                .collect();
            groups.sort_unstable_by_key(|g| g.key);
            let place = place_loudness(
                &groups,
                &sounds,
                (&place_curves, &own_layer_curves),
                &flight_lines,
                &passes_fn,
                Resolution::CLICK,
            )?;
            let mut heard: Vec<&Contributor> = all_contributors(&owned_sels)
                .filter(|c| listed(c))
                .collect();
            heard.sort_unstable_by_key(|c| c.group_key);
            let shares = row_shares(&owned_sels, &heard, (&lines, steady), &place_curves);
            let group_shares: Vec<(u64, f64)> = heard
                .iter()
                .zip(shares.listed)
                .map(|(c, s)| (c.group_key, s))
                .collect();
            Ok(PerReceiverFinal {
                loudness: place.place,
                distributions: place.distributions,
                layer_ndens: place.layers,
                layer_curves: own_layer_curves,
                group_shares,
                aircraft_share: shares.aircraft,
                rest_share: shares.rest,
            })
        })
        .collect()
}

/// Merges all ground contributors across all façade receivers by `group_key` using wall-length
/// energy weights, minimum horizontal distance, loudest piece display ref, and precomputed
/// loudness-weighted shares (for final updates).
fn merge_contributors(
    shared_layers: &[SharedLayer],
    walls: &[Wall],
    total_weight_m: f64,
    shares: Option<&HashMap<u64, f64>>,
) -> Vec<Contributor> {
    let mut by_key: HashMap<u64, Contributor> = HashMap::new();
    for layer in shared_layers.iter().filter(|l| l.layer != Layer::Aircraft) {
        for (rx, sel) in layer.receivers.iter().enumerate() {
            let alpha = walls[rx].weight_m / total_weight_m;
            for (&key, c) in &sel.contributors {
                let entry = by_key.entry(key).or_insert_with(|| Contributor {
                    group_key: c.group_key,
                    layer: c.layer,
                    energy: [0.0; PERIODS],
                    weather: Default::default(),
                    distance_m: c.distance_m,
                    slant_distance_m: c.slant_distance_m,
                    display: c.display,
                    display_lden: f64::NEG_INFINITY,
                    pieces: Vec::new(),
                    lines: Vec::new(),
                    heard: None,
                    nden_sone: None,
                    share: shares.map(|m| m.get(&key).copied().unwrap_or(0.0)),
                    path: Default::default(),
                });
                for p in 0..PERIODS {
                    entry.energy[p] += alpha * c.energy[p];
                }
                entry.distance_m = entry.distance_m.min(c.distance_m);
                entry.slant_distance_m = entry.slant_distance_m.min(c.slant_distance_m);
                let order = |d: DisplayRef| (d.ring, d.tile, d.attribute);
                if c.display_lden > entry.display_lden
                    || (c.display_lden == entry.display_lden
                        && order(c.display) < order(entry.display))
                {
                    entry.display = c.display;
                    entry.display_lden = c.display_lden;
                }
                if shares.is_none() {
                    entry.pieces.extend(c.pieces.iter().copied());
                    if entry.pieces.len() >= 2 * crate::update::CONTRIBUTOR_PIECES {
                        loudest_pieces(&mut entry.pieces);
                    }
                }
            }
        }
    }
    let mut out: Vec<Contributor> = by_key.into_values().collect();
    out.sort_unstable_by_key(|c| c.group_key);
    out
}

/// Scores each shown building row's own Nden (length-weighted mean of its own Nden across all
/// exposed façade receivers) and fills each part's pass rate at its nearest façade.
fn score_building_rows(
    rows: &mut [Row],
    displays: &HashMap<u64, serde_json::Value>,
    shared_layers: &[SharedLayer],
    walls: &[Wall],
    total_weight_m: f64,
    per_rx: &[PerReceiverFinal],
) {
    rows.par_iter_mut().for_each(|row| {
        for part in &mut row.parts {
            let display = &displays[&part.group_key];
            part.heard = passes_at(part, display);
            let mut sum_sone = 0.0;
            for (rx, wall) in walls.iter().enumerate() {
                let Some(c) = shared_layers[part.layer as usize].receivers[rx]
                    .contributors
                    .get(&part.group_key)
                else {
                    continue;
                };
                let curves = per_rx[rx]
                    .layer_curves
                    .iter()
                    .find(|(l, _)| *l == part.layer)
                    .map(|(_, c)| c)
                    .expect("layer curve");
                let line = Line::of(&c.group(), &Passes::read(part.layer, display));
                let alone = match &line {
                    Some(line) => crate::loudness::own_nden(Some(line), [0.0; PERIODS], curves),
                    None => crate::loudness::own_nden(None, c.energy, curves),
                };
                sum_sone += (wall.weight_m / total_weight_m) * alone;
            }
            part.nden_sone = Some(sum_sone);
        }
        row.nden_sone = if row.parts.len() == 1 {
            row.parts[0].nden_sone
        } else {
            let mut sum_sone = 0.0;
            for (rx, wall) in walls.iter().enumerate() {
                let mut lines = Vec::new();
                let mut steady = [0.0; PERIODS];
                let mut loudest_layer: Option<(f64, Layer)> = None;
                for part in &row.parts {
                    let Some(c) = shared_layers[part.layer as usize].receivers[rx]
                        .contributors
                        .get(&part.group_key)
                    else {
                        continue;
                    };
                    let display = &displays[&part.group_key];
                    let line = Line::of(&c.group(), &Passes::read(part.layer, display));
                    let energy_lden = lden_energy(&c.energy);
                    if loudest_layer.is_none_or(|(best, _)| energy_lden > best) {
                        loudest_layer = Some((energy_lden, part.layer));
                    }
                    match line {
                        Some(line) => lines.push(line),
                        None => (0..PERIODS).for_each(|p| steady[p] += c.energy[p]),
                    }
                }
                if let Some((_, layer)) = loudest_layer {
                    let curves = per_rx[rx]
                        .layer_curves
                        .iter()
                        .find(|(l, _)| *l == layer)
                        .map(|(_, c)| c)
                        .expect("layer curve");
                    let dist =
                        crate::percentiles::distributions_of(&lines, steady, Resolution::CLICK);
                    sum_sone += (wall.weight_m / total_weight_m)
                        * crate::loudness::loudness(&dist, curves).nden_sone;
                }
            }
            Some(sum_sone)
        };
    });
}
