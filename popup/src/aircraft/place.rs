//! Aircraft box evaluation over a place of weighted receivers: exact single-receiver evaluation
//! outdoors, exact all-wall evaluation under `--exact` or on a 1-wall building, and a two-pass
//! energy-unbiased sampler for multi-wall buildings.

use crate::aircraft::boxes::{
    AIRCRAFT_REACH_M, AircraftReceiver, FLIGHT_KINDS, ReceiverArea, ReceiverTileEnergy, box_at,
    box_passing, tile_lamax_bounds,
};
use crate::aircraft::flights::FlightTotals;
use crate::aircraft::{
    RingAircraft, RingTile, read_loudest, ring_aircraft, ring_aircraft_building,
};
use crate::selection::SplitMix;
use physics::bands::{PERIOD_HOURS, PERIODS, energy, lden_energy};
use physics::doc29::atmosphere::receiver_impedance_db;
use physics::doc29::boxes::minimum_line_slant_m;
use physics::doc29::npd::{NPD_NEAREST_SLANT_M, npd_ceiling_db};
use physics::doc29::screening::ReceiverHorizons;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use tiles::aircraft::{Aircraft, AircraftBox, Group};
use tiles::geo::{LocalFrame, TileId};

/// Highest-scoring boxes per ring promoted to exact all-wall evaluation.
const CERTAIN_BOXES_PER_RING: usize = 1_024;
/// Box chunk size per Rayon task in Pass 1 (keeps work balanced across threads with bounded
/// per-chunk accumulator memory).
const PASS_ONE_BOX_CHUNK: usize = 2_048;
/// Promoted-box batch size in Pass 2 (bounds the per-wall accumulation memory on buildings of
/// over a hundred walls).
const PROMOTED_BATCH: usize = 128;

/// Unscreened Lden ranking score of one box at the flight line's closest slant to `midpoint ±
/// half_extent` across `gradient ± gradient_spread`. Leaves out the positive wing-installation
/// gain (~0.4 dB near 50 deg elevation), so this is a ranking score for promotion rather than a
/// strict upper bound.
fn box_ranking_score(
    record: &AircraftBox,
    box_xy: [f64; 2],
    midpoint: [f64; 3],
    half_extent: [f64; 3],
    max_impedance_gain: f64,
) -> f64 {
    let centroid_m = [
        box_xy[0] - midpoint[0],
        box_xy[1] - midpoint[1],
        record.centroid_altitude_m - midpoint[2],
    ];
    let lo_slant = minimum_line_slant_m(
        centroid_m,
        record.axis_rad,
        record.gradient - record.gradient_spread,
        half_extent,
    );
    let slant_m = if record.gradient_spread == 0.0 {
        lo_slant
    } else {
        lo_slant.min(minimum_line_slant_m(
            centroid_m,
            record.axis_rad,
            record.gradient + record.gradient_spread,
            half_extent,
        ))
    }
    .max(NPD_NEAREST_SLANT_M);
    let impedance = match record.place.group {
        Group::FixedWing => max_impedance_gain,
        Group::Helicopter => 1.0,
    };
    let period_energies: [f64; PERIODS] = std::array::from_fn(|period| {
        let levels = &record.energy_db[period];
        if levels.iter().all(|&v| v == f64::NEG_INFINITY) {
            return 0.0;
        }
        let level_db = npd_ceiling_db(levels, slant_m);
        if level_db.is_finite() {
            energy(level_db) * impedance / (PERIOD_HOURS[period] * 3_600.0)
        } else {
            0.0
        }
    });
    lden_energy(&period_energies)
}

fn kinds_of(group: Group, energy: &[f64; PERIODS], fractions: &[[f64; 3]; PERIODS]) -> [f64; 4] {
    std::array::from_fn(|kind| {
        (0..PERIODS)
            .map(|period| {
                let mut alone = [0.0; PERIODS];
                alone[period] = energy[period];
                let share = match (group, kind) {
                    (Group::FixedWing, 0..=2) => fractions[period][kind],
                    (Group::Helicopter, 3) => 1.0,
                    _ => 0.0,
                };
                share * lden_energy(&alone)
            })
            .sum()
    })
}

/// Evaluates one ring's aircraft tiles for a place, returning per-receiver `RingAircraft` totals
/// and the drawn walls' second moment `[f64; PERIODS]` of the unpromoted one-wall sample on the
/// place mean energy (zero when the drawn wall hears nothing):
/// - `is_outdoor == true`: exact `ring_aircraft`, zero sample variance.
/// - `exact == true` or a 1-wall building: exact `ring_aircraft_building` with anchor flight list.
/// - fast multi-wall building (`count >= 2`): Pass 1 evaluates every in-reach box at one
///   deterministic uniform wall scaled by `M` (unbiased for mean linear energy, though scaling an
///   unpromoted box's occupancy by `M` on one wall approximates the pass distribution for loudness),
///   and Pass 2 promotes the top `CERTAIN_BOXES_PER_RING` highest-scoring boxes of the ring to
///   exact all-wall evaluation using each wall's own horizon.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_ring_aircraft(
    tiles: &[RingTile<'_>],
    frame: &LocalFrame,
    receivers: &[AircraftReceiver],
    weights: &[f64],
    horizons: &[impl ReceiverHorizons + Sync],
    anchor: (AircraftReceiver, &(impl ReceiverHorizons + Sync)),
    flights: &mut FlightTotals,
    is_outdoor: bool,
    exact: bool,
    seed: u64,
) -> (Vec<RingAircraft>, [f64; PERIODS]) {
    let count = receivers.len();
    if count == 0 {
        return (Vec::new(), [0.0; PERIODS]);
    }
    if is_outdoor {
        return (
            vec![ring_aircraft(
                tiles,
                frame,
                receivers[0],
                &horizons[0],
                flights,
            )],
            [0.0; PERIODS],
        );
    }
    if exact || count == 1 {
        return (
            ring_aircraft_building(tiles, frame, receivers, horizons, anchor, flights),
            [0.0; PERIODS],
        );
    }

    // Anchor top-10 flight search (identical to exact path).
    let (anchor_receiver, anchor_horizons) = anchor;
    let bounds: Vec<(f64, usize, usize)> = tiles
        .par_iter()
        .enumerate()
        .flat_map_iter(|(tile_index, ring_tile)| {
            tile_lamax_bounds(&ring_tile.heard, ring_tile.tile, frame, anchor_receiver)
                .into_iter()
                .map(move |(box_index, bound)| (bound, tile_index, box_index))
        })
        .collect();
    let heard: Vec<(TileId, Aircraft)> = tiles.iter().map(|rt| (rt.tile, rt.heard)).collect();
    read_loudest(
        bounds,
        &heard,
        (frame, anchor_receiver, anchor_horizons),
        flights,
    );

    let area = ReceiverArea::from_points(receivers.iter().map(|r| (r.position, r.altitude_m)));
    let area_midpoint = [
        0.5 * (area.low[0] + area.high[0]),
        0.5 * (area.low[1] + area.high[1]),
        0.5 * (area.altitudes_m[0] + area.altitudes_m[1]),
    ];
    let area_half_extent = [
        0.5 * (area.high[0] - area.low[0]),
        0.5 * (area.high[1] - area.low[1]),
        0.5 * (area.altitudes_m[1] - area.altitudes_m[0]),
    ];
    let impedance_gains: Vec<f64> = receivers
        .iter()
        .map(|r| energy(receiver_impedance_db(r.altitude_m)))
        .collect();
    let max_impedance = impedance_gains.iter().copied().fold(0.0, f64::max);
    let tile_metres = [frame.east_m_per_unit, frame.north_m_per_unit];
    let scale = count as f64;

    #[derive(Clone, Copy)]
    struct PromotedBox {
        score_bits: u64,
        tile_index: usize,
        box_index: usize,
        sampled_wall: usize,
        in_reach_at_sampled: bool,
        box_xy: [f64; 2],
        sampled_energy: [f64; PERIODS],
        passing: [f64; PERIODS],
        sampled_kinds: [f64; FLIGHT_KINDS],
    }

    let work_chunks: Vec<(usize, usize, usize)> = tiles
        .iter()
        .enumerate()
        .flat_map(|(tile_index, ring_tile)| {
            let box_count = ring_tile.heard.box_count();
            (0..box_count.div_ceil(PASS_ONE_BOX_CHUNK)).map(move |chunk| {
                let start = chunk * PASS_ONE_BOX_CHUNK;
                (
                    tile_index,
                    start,
                    (start + PASS_ONE_BOX_CHUNK).min(box_count),
                )
            })
        })
        .collect();

    type ChunkOutput = (Vec<ReceiverTileEnergy>, Vec<PromotedBox>, [f64; PERIODS]);
    let chunk_results: Vec<ChunkOutput> = work_chunks
        .into_par_iter()
        .map(|(tile_index, start, end)| {
            let ring_tile = &tiles[tile_index];
            let tile_hash = (u64::from(ring_tile.tile.x) << 32) ^ u64::from(ring_tile.tile.y);
            let mut local: Vec<ReceiverTileEnergy> =
                (0..count).map(|_| ReceiverTileEnergy::default()).collect();
            let mut top: BinaryHeap<Reverse<(u64, usize)>> =
                BinaryHeap::with_capacity(CERTAIN_BOXES_PER_RING + 1);
            let mut kept: Vec<PromotedBox> = Vec::new();
            let mut chunk_variance = [0.0; PERIODS];

            for box_index in start..end {
                let centroid = ring_tile.heard.box_centroid(box_index);
                let global = ring_tile.tile.global(centroid);
                let box_xy = frame.metres_of_steps([global.x as f64, global.y as f64]);
                let gap_x = (area.low[0] - box_xy[0])
                    .max(box_xy[0] - area.high[0])
                    .max(0.0);
                let gap_y = (area.low[1] - box_xy[1])
                    .max(box_xy[1] - area.high[1])
                    .max(0.0);
                if gap_x.hypot(gap_y) > AIRCRAFT_REACH_M {
                    continue;
                }
                let record = ring_tile.heard.aircraft_box(box_index);
                let score = box_ranking_score(
                    &record,
                    box_xy,
                    area_midpoint,
                    area_half_extent,
                    max_impedance,
                );
                let passing = box_passing(&ring_tile.heard, &record, tile_metres);
                let mut rng = SplitMix(
                    seed ^ tile_hash.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (box_index as u64),
                );
                let sampled_wall = (rng.next_u64() as usize) % count;
                let offset = [
                    box_xy[0] - receivers[sampled_wall].position[0],
                    box_xy[1] - receivers[sampled_wall].position[1],
                ];
                let in_reach_at_sampled = offset[0].hypot(offset[1]) <= AIRCRAFT_REACH_M;
                let (sampled_energy, sampled_kinds) = if in_reach_at_sampled {
                    let (period_energy, sel) = box_at(
                        &record,
                        offset,
                        receivers[sampled_wall].altitude_m,
                        &horizons[sampled_wall],
                        impedance_gains[sampled_wall],
                    );
                    let kinds = kinds_of(
                        record.place.group,
                        &period_energy,
                        &sel.installation_fractions,
                    );
                    let slot = &mut local[sampled_wall];
                    slot.boxes += 1;
                    let wall_scale = weights[sampled_wall] * scale;
                    for period in 0..PERIODS {
                        slot.energy[period] += scale * period_energy[period];
                        slot.passes.add_pass(
                            period,
                            scale * period_energy[period],
                            scale * passing[period],
                        );
                        let weighted_sample = wall_scale * period_energy[period];
                        chunk_variance[period] += weighted_sample * weighted_sample;
                    }
                    for (dst, val) in slot.kinds.iter_mut().zip(kinds) {
                        *dst += scale * val;
                    }
                    (period_energy, kinds)
                } else {
                    ([0.0; PERIODS], [0.0; FLIGHT_KINDS])
                };

                if score > 0.0 {
                    let bits = score.to_bits();
                    let entry = PromotedBox {
                        score_bits: bits,
                        tile_index,
                        box_index,
                        sampled_wall,
                        in_reach_at_sampled,
                        box_xy,
                        sampled_energy,
                        passing,
                        sampled_kinds,
                    };
                    if top.len() < CERTAIN_BOXES_PER_RING {
                        let id = kept.len();
                        kept.push(entry);
                        top.push(Reverse((bits, id)));
                    } else if let Some(&Reverse((min_bits, _))) = top.peek()
                        && bits > min_bits
                    {
                        let Reverse((_, evict)) = top.pop().unwrap();
                        kept[evict] = entry;
                        top.push(Reverse((bits, evict)));
                    }
                }
            }
            (local, kept, chunk_variance)
        })
        .collect();

    let mut totals: Vec<RingAircraft> = (0..count)
        .map(|_| RingAircraft {
            energy: [0.0; PERIODS],
            kinds: [0.0; FLIGHT_KINDS],
            passes: Default::default(),
            heard: 0,
        })
        .collect();
    let mut all_promoted: Vec<PromotedBox> = Vec::new();
    let mut sample_variance = [0.0; PERIODS];
    for (local, kept, chunk_variance) in chunk_results {
        for (dst, src) in totals.iter_mut().zip(local) {
            for (d, s) in dst.energy.iter_mut().zip(src.energy) {
                *d += s;
            }
            for (d, s) in dst.kinds.iter_mut().zip(src.kinds) {
                *d += s;
            }
            dst.passes.add(&src.passes);
            dst.heard += src.boxes;
        }
        for (dst, val) in sample_variance.iter_mut().zip(chunk_variance) {
            *dst += val;
        }
        all_promoted.extend(kept);
    }

    // Pass 2: select global top `CERTAIN_BOXES_PER_RING` highest-scoring boxes of this ring,
    // remove their Pass-1 scaled sample from `sampled_wall`, and evaluate them at all `M` walls.
    all_promoted.sort_unstable_by(|a, b| {
        b.score_bits
            .cmp(&a.score_bits)
            .then(a.tile_index.cmp(&b.tile_index))
            .then(a.box_index.cmp(&b.box_index))
    });
    all_promoted.truncate(CERTAIN_BOXES_PER_RING);

    for promoted in &all_promoted {
        if !promoted.in_reach_at_sampled {
            continue;
        }
        let dst = &mut totals[promoted.sampled_wall];
        dst.heard = dst.heard.saturating_sub(1);
        let wall_scale = weights[promoted.sampled_wall] * scale;
        for (period, variance_slot) in sample_variance.iter_mut().enumerate() {
            let scaled_energy = scale * promoted.sampled_energy[period];
            let scaled_passing = scale * promoted.passing[period];
            dst.energy[period] = (dst.energy[period] - scaled_energy).max(0.0);
            dst.passes
                .remove_pass(period, scaled_energy, scaled_passing);
            let weighted_sample = wall_scale * promoted.sampled_energy[period];
            *variance_slot = (*variance_slot - weighted_sample * weighted_sample).max(0.0);
        }
        for (kind, &val) in promoted.sampled_kinds.iter().enumerate() {
            dst.kinds[kind] = (dst.kinds[kind] - scale * val).max(0.0);
        }
    }

    // Evaluate promoted boxes in bounded batches so peak memory stays small on dense buildings.
    type WallBoxEval = (bool, [f64; PERIODS], [f64; FLIGHT_KINDS], [f64; PERIODS]);
    for batch in all_promoted.chunks(PROMOTED_BATCH) {
        let exact_batch: Vec<Vec<WallBoxEval>> = batch
            .par_iter()
            .map(|promoted| {
                let ring_tile = &tiles[promoted.tile_index];
                let record = ring_tile.heard.aircraft_box(promoted.box_index);
                (0..count)
                    .map(|rx| {
                        if rx == promoted.sampled_wall {
                            return (
                                promoted.in_reach_at_sampled,
                                promoted.sampled_energy,
                                promoted.sampled_kinds,
                                promoted.passing,
                            );
                        }
                        let offset = [
                            promoted.box_xy[0] - receivers[rx].position[0],
                            promoted.box_xy[1] - receivers[rx].position[1],
                        ];
                        if offset[0].hypot(offset[1]) > AIRCRAFT_REACH_M {
                            return (false, [0.0; PERIODS], [0.0; FLIGHT_KINDS], [0.0; PERIODS]);
                        }
                        let (period_energy, sel) = box_at(
                            &record,
                            offset,
                            receivers[rx].altitude_m,
                            &horizons[rx],
                            impedance_gains[rx],
                        );
                        let kinds = kinds_of(
                            record.place.group,
                            &period_energy,
                            &sel.installation_fractions,
                        );
                        (true, period_energy, kinds, promoted.passing)
                    })
                    .collect()
            })
            .collect();
        for per_wall in exact_batch {
            for (rx, (in_reach, period_energy, kinds, passing)) in per_wall.into_iter().enumerate()
            {
                if !in_reach {
                    continue;
                }
                let dst = &mut totals[rx];
                for period in 0..PERIODS {
                    dst.energy[period] += period_energy[period];
                    dst.passes
                        .add_pass(period, period_energy[period], passing[period]);
                }
                for (d, s) in dst.kinds.iter_mut().zip(kinds) {
                    *d += s;
                }
                dst.heard += 1;
            }
        }
    }
    (totals, sample_variance)
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
