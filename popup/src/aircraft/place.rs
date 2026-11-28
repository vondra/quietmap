//! Aircraft box evaluation over a place of weighted receivers: exact single-receiver evaluation
//! outdoors, exact all-wall evaluation under `--exact`, and unbiased certainty-plus-sampled
//! evaluation for fast multi-receiver buildings.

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
use physics::doc29::npd::NPD_DISTANCES;
use physics::doc29::screening::ReceiverHorizons;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use tiles::aircraft::{Aircraft, AircraftBox, Group};
use tiles::geo::{LocalFrame, TileId};

/// Standard Doc 29 NPD slant distances (m): 200 ft to 25,000 ft.
const NPD_SLANTS_M: [f64; NPD_DISTANCES] = [
    60.96, 121.92, 192.024, 304.8, 609.6, 1_219.2, 1_920.24, 3_048.0, 4_876.8, 7_620.0,
];
/// Highest-ceiling boxes per ring evaluated exactly at every wall.
const CERTAIN_BOXES_PER_RING: usize = 1_024;
/// Only single-receiver outdoor clicks bypass the two-pass building path (`count == 1` above).
const EXACT_ALL_WALL_RECEIVERS: usize = 1;

fn interp_npd_db(levels: &[f64; NPD_DISTANCES], slant_m: f64) -> f64 {
    if slant_m <= NPD_SLANTS_M[0] {
        return levels[0];
    }
    if slant_m >= NPD_SLANTS_M[NPD_DISTANCES - 1] {
        let last = levels[NPD_DISTANCES - 1];
        return if last.is_finite() {
            last - 20.0 * (slant_m / NPD_SLANTS_M[NPD_DISTANCES - 1]).log10()
        } else {
            f64::NEG_INFINITY
        };
    }
    let hi = NPD_SLANTS_M
        .partition_point(|&d| d < slant_m)
        .clamp(1, NPD_DISTANCES - 1);
    let lo = hi - 1;
    let t =
        (slant_m.ln() - NPD_SLANTS_M[lo].ln()) / (NPD_SLANTS_M[hi].ln() - NPD_SLANTS_M[lo].ln());
    levels[lo] + t * (levels[hi] - levels[lo])
}

/// Cheap unscreened Lden ceiling of one box at the closest slant to `area` (5 ns, zero screening).
fn box_unscreened_ceiling(
    record: &AircraftBox,
    box_xy: [f64; 2],
    area: ReceiverArea,
    max_impedance_gain: f64,
) -> f64 {
    let gx = (area.low[0] - box_xy[0])
        .max(box_xy[0] - area.high[0])
        .max(0.0);
    let gy = (area.low[1] - box_xy[1])
        .max(box_xy[1] - area.high[1])
        .max(0.0);
    let dz = (area.altitudes_m[0] - record.centroid_altitude_m)
        .max(record.centroid_altitude_m - area.altitudes_m[1])
        .max(0.0);
    let slant_m = gx.hypot(gy).hypot(dz).max(NPD_SLANTS_M[0]);
    let imp = match record.place.group {
        Group::FixedWing => max_impedance_gain,
        Group::Helicopter => 1.0,
    };
    let e: [f64; PERIODS] = std::array::from_fn(|p| {
        let levels = &record.energy_db[p];
        if levels.iter().all(|&v| v == f64::NEG_INFINITY) {
            return 0.0;
        }
        let db = interp_npd_db(levels, slant_m);
        if db.is_finite() {
            energy(db) * imp / (PERIOD_HOURS[p] * 3_600.0)
        } else {
            0.0
        }
    });
    lden_energy(&e)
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

/// Evaluates one ring's aircraft tiles for a place:
/// - `receivers.len() == 1` (outdoor click): exact `ring_aircraft`, bit-identical to r096.
/// - `exact == true` or `receivers.len() <= 4`: exact every-box × every-wall evaluation.
/// - fast multi-receiver building: evaluates every in-reach box at one deterministic uniform wall
///   (scaled by `M` in energy, passing time and kinds so every wall's `FlightPasses` keeps its
///   exact level distribution), then promotes the top 512 highest-ceiling boxes of the ring to
///   exact all-wall evaluation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_ring_aircraft(
    tiles: &[RingTile<'_>],
    frame: &LocalFrame,
    receivers: &[AircraftReceiver],
    horizons: &[impl ReceiverHorizons + Sync],
    anchor: (AircraftReceiver, &(impl ReceiverHorizons + Sync)),
    flights: &mut FlightTotals,
    exact: bool,
    seed: u64,
) -> Vec<RingAircraft> {
    let count = receivers.len();
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![ring_aircraft(
            tiles,
            frame,
            receivers[0],
            &horizons[0],
            flights,
        )];
    }
    if exact || count <= EXACT_ALL_WALL_RECEIVERS {
        return ring_aircraft_building(tiles, frame, receivers, horizons, anchor, flights);
    }

    // Anchor top-10 flight search (identical to exact path).
    let (anchor_rx, anchor_horizons) = anchor;
    let bounds: Vec<(f64, usize, usize)> = tiles
        .par_iter()
        .enumerate()
        .flat_map_iter(|(tile_idx, rt)| {
            tile_lamax_bounds(&rt.heard, rt.tile, frame, anchor_rx)
                .into_iter()
                .map(move |(box_idx, bound)| (bound, tile_idx, box_idx))
        })
        .collect();
    let heard: Vec<(TileId, Aircraft)> = tiles.iter().map(|rt| (rt.tile, rt.heard)).collect();
    read_loudest(bounds, &heard, (frame, anchor_rx, anchor_horizons), flights);

    let area = ReceiverArea::from_points(receivers.iter().map(|r| (r.position, r.altitude_m)));
    let impedance_gains: Vec<f64> = receivers
        .iter()
        .map(|r| energy(receiver_impedance_db(r.altitude_m)))
        .collect();
    let max_imp = impedance_gains.iter().copied().fold(0.0, f64::max);
    let tile_m = [frame.east_m_per_unit, frame.north_m_per_unit];
    let scale = count as f64;

    // Pass 1: single parallel scan over all tiles' boxes. Each in-reach box evaluates at 1 uniform
    // deterministic wall (scaled by M) and reports its unscreened ceiling for top-512 promotion.
    #[derive(Clone, Copy)]
    struct Promoted {
        ceil_bits: u64,
        tile_idx: usize,
        box_idx: usize,
        rx0: usize,
        box_xy: [f64; 2],
        energy0: [f64; PERIODS],
        passing: [f64; PERIODS],
        kinds0: [f64; FLIGHT_KINDS],
    }

    const CHUNK: usize = 2_048;
    let work_chunks: Vec<(usize, usize, usize)> = tiles
        .iter()
        .enumerate()
        .flat_map(|(tile_idx, rt)| {
            let n = rt.heard.box_count();
            (0..n.div_ceil(CHUNK)).map(move |c| {
                let start = c * CHUNK;
                (tile_idx, start, (start + CHUNK).min(n))
            })
        })
        .collect();

    let chunk_results: Vec<(Vec<ReceiverTileEnergy>, Vec<Promoted>)> = work_chunks
        .into_par_iter()
        .map(|(tile_idx, start, end)| {
            let rt = &tiles[tile_idx];
            let tile_hash = (u64::from(rt.tile.x) << 32) ^ u64::from(rt.tile.y);
            let mut local: Vec<ReceiverTileEnergy> =
                (0..count).map(|_| ReceiverTileEnergy::default()).collect();
            let mut top: BinaryHeap<Reverse<(u64, usize)>> =
                BinaryHeap::with_capacity(CERTAIN_BOXES_PER_RING + 1);
            let mut kept: Vec<Promoted> = Vec::new();
            for box_idx in start..end {
                let centroid = rt.heard.box_centroid(box_idx);
                let global = rt.tile.global(centroid);
                let box_xy = frame.metres_of_steps([global.x as f64, global.y as f64]);
                let gx = (area.low[0] - box_xy[0])
                    .max(box_xy[0] - area.high[0])
                    .max(0.0);
                let gy = (area.low[1] - box_xy[1])
                    .max(box_xy[1] - area.high[1])
                    .max(0.0);
                if gx.hypot(gy) > AIRCRAFT_REACH_M {
                    continue;
                }
                let record = rt.heard.aircraft_box(box_idx);
                let ceil = box_unscreened_ceiling(&record, box_xy, area, max_imp);
                let passing = box_passing(&rt.heard, &record, tile_m);
                let mut rng = SplitMix(
                    seed ^ tile_hash.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (box_idx as u64),
                );
                let rx0 = (rng.next_u64() as usize) % count;
                let off = [
                    box_xy[0] - receivers[rx0].position[0],
                    box_xy[1] - receivers[rx0].position[1],
                ];
                let (e0, k0) = if off[0].hypot(off[1]) <= AIRCRAFT_REACH_M {
                    let (e, sel) = box_at(
                        &record,
                        off,
                        receivers[rx0].altitude_m,
                        &horizons[rx0],
                        impedance_gains[rx0],
                    );
                    let k = kinds_of(record.place.group, &e, &sel.installation_fractions);
                    let slot = &mut local[rx0];
                    slot.boxes += 1;
                    for p in 0..PERIODS {
                        slot.energy[p] += scale * e[p];
                        slot.passes.add_pass(p, scale * e[p], scale * passing[p]);
                    }
                    for (dst, val) in slot.kinds.iter_mut().zip(k) {
                        *dst += scale * val;
                    }
                    (e, k)
                } else {
                    ([0.0; PERIODS], [0.0; FLIGHT_KINDS])
                };

                if ceil > 0.0 {
                    let bits = ceil.to_bits();
                    if top.len() < CERTAIN_BOXES_PER_RING {
                        let id = kept.len();
                        kept.push(Promoted {
                            ceil_bits: bits,
                            tile_idx,
                            box_idx,
                            rx0,
                            box_xy,
                            energy0: e0,
                            passing,
                            kinds0: k0,
                        });
                        top.push(Reverse((bits, id)));
                    } else if let Some(&Reverse((min_bits, _))) = top.peek()
                        && bits > min_bits
                    {
                        let Reverse((_, evict)) = top.pop().unwrap();
                        kept[evict] = Promoted {
                            ceil_bits: bits,
                            tile_idx,
                            box_idx,
                            rx0,
                            box_xy,
                            energy0: e0,
                            passing,
                            kinds0: k0,
                        };
                        top.push(Reverse((bits, evict)));
                    }
                }
            }
            (local, kept)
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
    let mut all_promoted: Vec<Promoted> = Vec::new();
    for (local, kept) in chunk_results {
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
        all_promoted.extend(kept);
    }

    // Pass 2: select global top `CERTAIN_BOXES_PER_RING` highest-ceiling boxes of this ring,
    // remove their Pass-1 scaled sample from `rx0`, and evaluate them exactly at all `M` walls.
    all_promoted.sort_unstable_by(|a, b| {
        b.ceil_bits
            .cmp(&a.ceil_bits)
            .then(a.tile_idx.cmp(&b.tile_idx))
            .then(a.box_idx.cmp(&b.box_idx))
    });
    all_promoted.truncate(CERTAIN_BOXES_PER_RING);

    // Subtract Pass-1 scaled contribution of promoted boxes from their sampled wall `rx0`.
    for p in &all_promoted {
        let dst = &mut totals[p.rx0];
        for period in 0..PERIODS {
            dst.energy[period] = (dst.energy[period] - scale * p.energy0[period]).max(0.0);
            if p.energy0[period] > 0.0 && p.passing[period] > 0.0 {
                let level_db = 10.0 * (p.energy0[period] / p.passing[period]).log10();
                let class = (((level_db - crate::aircraft::PASS_LOWEST_DB)
                    / crate::aircraft::PASS_CLASS_DB)
                    .max(0.0) as usize)
                    .min(crate::aircraft::PASS_CLASSES - 1);
                dst.passes.energy[period][class] =
                    (dst.passes.energy[period][class] - scale * p.energy0[period]).max(0.0);
                dst.passes.passing[period][class] =
                    (dst.passes.passing[period][class] - scale * p.passing[period]).max(0.0);
            }
        }
        for (k, &v) in p.kinds0.iter().enumerate() {
            dst.kinds[k] = (dst.kinds[k] - scale * v).max(0.0);
        }
    }

    // Evaluate every promoted box at all `M` walls in parallel.
    type WallBoxEval = ([f64; PERIODS], [f64; FLIGHT_KINDS], [f64; PERIODS]);
    let exact_prom: Vec<Vec<WallBoxEval>> = all_promoted
        .par_iter()
        .map(|p| {
            let rt = &tiles[p.tile_idx];
            let record = rt.heard.aircraft_box(p.box_idx);
            (0..count)
                .map(|rx| {
                    let off = [
                        p.box_xy[0] - receivers[rx].position[0],
                        p.box_xy[1] - receivers[rx].position[1],
                    ];
                    if off[0].hypot(off[1]) > AIRCRAFT_REACH_M {
                        return ([0.0; PERIODS], [0.0; FLIGHT_KINDS], [0.0; PERIODS]);
                    }
                    let (e, sel) = box_at(
                        &record,
                        off,
                        receivers[rx].altitude_m,
                        &horizons[rx],
                        impedance_gains[rx],
                    );
                    let k = kinds_of(record.place.group, &e, &sel.installation_fractions);
                    (e, k, p.passing)
                })
                .collect()
        })
        .collect();
    for per_rx in exact_prom {
        for (rx, (e, k, passing)) in per_rx.into_iter().enumerate() {
            let dst = &mut totals[rx];
            for period in 0..PERIODS {
                dst.energy[period] += e[period];
                dst.passes.add_pass(period, e[period], passing[period]);
            }
            for (d, s) in dst.kinds.iter_mut().zip(k) {
                *d += s;
            }
            dst.heard += 1;
        }
    }
    totals
}
