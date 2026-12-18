//! Candidate filtering and block-pruned LAmax moment search for one flight across a square.

use super::counts::{EVENT_BANDS_DB, Peak, louder};
use super::receivers::{
    BLOCK, BLOCKS, CELLS, EVENTS_REACH_M, IMPEDANCE_MARGIN_DB, RECEIVER_HEIGHT_M, Receivers,
};
use crate::boxes::emission_of;
use crate::boxes::read::{FLAG_SECONDARY_ONLY, FlightSegment};
use physics::doc29::atmosphere::PlaceAtmosphere;
use physics::doc29::corrections::INSTALLATION_CORRECTION_MAX_DB;
use physics::doc29::segment::{
    SegmentEmission, closest_points, lmax_db_with_impedance, lmax_reach_m,
};
use std::collections::HashMap;
use tiles::aircraft_events::CELLS_PER_SIDE;
use tiles::geo::{MAX_LATITUDE_DEG, Mercator, TILES_PER_AXIS, wrap_x};

/// A flight's loudest moments at the cells it reaches, by cell index: over its primary segments
/// and over all of them (only moments of the lowest band and above).
pub(super) type CellMoments = Vec<(u32, [Option<Peak>; 2])>;

/// One block's loudest moments of the flight so far, and per provider the quietest of them over
/// its cells (-inf while a cell has none): no segment whose bound stays under it can change the
/// block.
struct BlockMoments {
    cells: [[Option<Peak>; 2]; BLOCK * BLOCK],
    floor_db: [f64; 2],
}

impl BlockMoments {
    fn new() -> Self {
        BlockMoments {
            cells: [[None; 2]; BLOCK * BLOCK],
            floor_db: [f64::NEG_INFINITY; 2],
        }
    }

    fn update_floor(&mut self) {
        self.floor_db = [0, 1].map(|provider| {
            self.cells
                .iter()
                .map(|cell| cell[provider].map_or(f64::NEG_INFINITY, |peak| peak.lmax_db))
                .fold(f64::INFINITY, f64::min)
        });
    }
}

/// A segment of the flight that can reach the lowest band somewhere: its emission, its ends,
/// its lowest altitude, its reach (m) and the most its maximum level can be anywhere (dB).
struct Candidate<'a> {
    segment: &'a FlightSegment,
    emission: SegmentEmission,
    ends: [Mercator; 2],
    lowest_m: f64,
    reach_m: f64,
    bound_db: f64,
}

fn local_offset(
    at: Mercator,
    scales: [f64; 2],
    position: Mercator,
    metres: f64,
    below: f64,
) -> [f64; 3] {
    [
        wrap_x(position.x - at.x) * scales[0],
        (at.y - position.y) * scales[1],
        metres - below,
    ]
}

fn collect_candidates<'a>(
    segments: &[&'a FlightSegment],
    receivers: &Receivers,
    place: &PlaceAtmosphere,
    least_scales: [f64; 2],
) -> Vec<Candidate<'a>> {
    let lowest_band = EVENT_BANDS_DB[0];
    // The square's box widened by the reach (Mercator units): a segment beyond it reaches none of
    // its cells, before its emission and reach are worked out.
    let margin = [
        EVENTS_REACH_M / least_scales[0],
        EVENTS_REACH_M / least_scales[1],
    ];
    let side = (CELLS / CELLS_PER_SIDE) as f64;
    // The same box in degrees, a millionth of a degree wider: a segment whose ends both lie
    // beyond one of its sides is beyond the box, found without projecting its ends (the ends'
    // latitudes clamped as the projection clamps them; east and west split at the antipode, as
    // `wrap_x` splits, ends near it left to the projection).
    let degrees_per_unit = 360.0 / f64::from(TILES_PER_AXIS);
    let west_deg = receivers.west * degrees_per_unit - 180.0;
    let (west_margin_deg, east_margin_deg) = (
        -margin[0] * degrees_per_unit,
        (side + margin[0]) * degrees_per_unit,
    );
    let latitude = |y: f64| Mercator { x: 0.0, y }.to_degrees().0;
    let (north_deg, south_deg) = (
        latitude(receivers.north - margin[1]),
        latitude(receivers.north + side + margin[1]),
    );
    let slack_deg = 1e-6;
    let beyond_in_degrees = |segment: &FlightSegment| {
        let east = |end: [f64; 3]| (end[1] - west_deg + 180.0).rem_euclid(360.0) - 180.0;
        let lat = |end: [f64; 3]| end[0].clamp(-MAX_LATITUDE_DEG, MAX_LATITUDE_DEG);
        let [east0, east1] = [east(segment.start), east(segment.end)];
        let [lat0, lat1] = [lat(segment.start), lat(segment.end)];
        let near_antipode = east0.abs() > 170.0 || east1.abs() > 170.0;
        (!near_antipode
            && (east0.max(east1) < west_margin_deg - slack_deg
                || east0.min(east1) > east_margin_deg + slack_deg))
            || lat0.min(lat1) > north_deg + slack_deg
            || lat0.max(lat1) < south_deg - slack_deg
    };
    let mut candidates: Vec<Candidate> = segments
        .iter()
        .filter_map(|&segment| {
            if beyond_in_degrees(segment) {
                return None;
            }
            let ends =
                [segment.start, segment.end].map(|end| Mercator::from_degrees(end[0], end[1]));
            let [x0, x1] = ends.map(|end| wrap_x(end.x - receivers.west));
            let [y0, y1] = ends.map(|end| end.y - receivers.north);
            if x0.max(x1) < -margin[0]
                || x0.min(x1) > side + margin[0]
                || y0.max(y1) < -margin[1]
                || y0.min(y1) > side + margin[1]
            {
                return None;
            }
            let (_, emission) = emission_of(segment)?;
            // The receivers' square's atmosphere, as the popup's flight list reads its place's.
            let emission = emission.in_atmosphere(place);
            let lowest_m = segment.start[2].min(segment.end[2]);
            let above_m = (lowest_m - receivers.highest_m).max(0.0);
            // Its most anywhere: below the lowest band (a cruise high above) every cell's bound
            // is too, and its reach is not sought.
            let bound_db = emission.lamax_db(above_m.max(1.0))
                + INSTALLATION_CORRECTION_MAX_DB
                + IMPEDANCE_MARGIN_DB;
            if bound_db < lowest_band {
                return None;
            }
            let reach_slant_m = lmax_reach_m(&emission, lowest_band - IMPEDANCE_MARGIN_DB);
            if reach_slant_m <= above_m {
                return None;
            }
            let reach_m = (reach_slant_m * reach_slant_m - above_m * above_m)
                .sqrt()
                .min(EVENTS_REACH_M);
            Some(Candidate {
                segment,
                emission,
                ends,
                lowest_m,
                reach_m,
                bound_db,
            })
        })
        .collect();
    // The loudest first: their moments let the blocks skip the quieter segments.
    candidates.sort_by(|a, b| b.bound_db.total_cmp(&a.bound_db));
    candidates
}

fn evaluate_block(
    candidate: &Candidate<'_>,
    receivers: &Receivers,
    (block_row, block_column): (usize, usize),
    blocks: &mut HashMap<u32, BlockMoments>,
) {
    let lowest_band = EVENT_BANDS_DB[0];
    let (segment, emission) = (candidate.segment, &candidate.emission);
    let secondary = segment.flags & FLAG_SECONDARY_ONLY != 0;
    let provider = usize::from(secondary);
    let [start_position, end_position] = candidate.ends;
    let block = block_row * BLOCKS + block_column;
    // The block's centre and half diagonal, in its middle row's metres.
    let middle_row = block_row * BLOCK + BLOCK / 2;
    let scales = receivers.scales[middle_row];
    let centre = Mercator {
        x: receivers.west
            + (block_column * BLOCK) as f64 / CELLS_PER_SIDE as f64
            + 0.5 * BLOCK as f64 / CELLS_PER_SIDE as f64,
        y: receivers.north
            + (block_row * BLOCK) as f64 / CELLS_PER_SIDE as f64
            + 0.5 * BLOCK as f64 / CELLS_PER_SIDE as f64,
    };
    let side = BLOCK as f64 / CELLS_PER_SIDE as f64;
    let half_diagonal_m = 0.5 * (side * scales[0]).hypot(side * scales[1]);
    let horizontal_m = horizontal_distance_m(
        local_offset(centre, scales, start_position, segment.start[2], 0.0),
        local_offset(centre, scales, end_position, segment.end[2], 0.0),
    ) - half_diagonal_m;
    if horizontal_m > candidate.reach_m {
        return;
    }
    let top_m = receivers.block_tops_m[block];
    let nearest_m = horizontal_m
        .max(0.0)
        .hypot((candidate.lowest_m - top_m).max(0.0));
    let bound = emission.lamax_db(nearest_m) + INSTALLATION_CORRECTION_MAX_DB + IMPEDANCE_MARGIN_DB;
    if bound < lowest_band {
        return;
    }
    let state = blocks.entry(block as u32).or_insert_with(BlockMoments::new);
    if state.floor_db[provider] >= bound {
        return;
    }
    let mut changed = false;
    // Per row of the block, the columns whose cells can lie within the reach.
    let windows: [std::ops::Range<usize>; BLOCK] = std::array::from_fn(|row_in_block| {
        let row = block_row * BLOCK + row_in_block;
        let first = receivers.positions[row * CELLS + block_column * BLOCK];
        let scales = receivers.scales[row];
        let flat = |position: Mercator| {
            let [east, north, _] = local_offset(first, scales, position, 0.0, 0.0);
            [east, north]
        };
        let cell_m = scales[0] / CELLS_PER_SIDE as f64;
        columns_within(
            flat(start_position),
            flat(end_position),
            candidate.reach_m,
            cell_m,
        )
    });
    for (slot, cell) in state.cells.iter_mut().enumerate() {
        if !windows[slot / BLOCK].contains(&(slot % BLOCK)) {
            continue;
        }
        let row = block_row * BLOCK + slot / BLOCK;
        let column = block_column * BLOCK + slot % BLOCK;
        let index = row * CELLS + column;
        let (at, altitude_m) = (receivers.positions[index], receivers.altitudes_m[index]);
        let row_scales = receivers.scales[row];
        let (start_m, end_m) = (
            local_offset(at, row_scales, start_position, segment.start[2], altitude_m),
            local_offset(at, row_scales, end_position, segment.end[2], altitude_m),
        );
        let horizontal_m = horizontal_distance_m(start_m, end_m);
        if horizontal_m > candidate.reach_m {
            continue;
        }
        // The nearest the segment comes bounds what it can reach here.
        let nearest_m = horizontal_m.hypot((candidate.lowest_m - altitude_m).max(0.0));
        let bound =
            emission.lamax_db(nearest_m) + INSTALLATION_CORRECTION_MAX_DB + IMPEDANCE_MARGIN_DB;
        if bound < lowest_band || cell[provider].is_some_and(|peak| peak.lmax_db >= bound) {
            continue;
        }
        let closest = closest_points(start_m, end_m);
        let lmax_db = lmax_db_with_impedance(emission, &closest, receivers.impedances_db[index]);
        if lmax_db < lowest_band {
            continue;
        }
        let peak = Some(Peak {
            lmax_db,
            period: segment.period,
            height_m: closest.on_segment_m[2] + RECEIVER_HEIGHT_M,
        });
        if !secondary {
            cell[0] = louder(cell[0], peak);
        }
        cell[1] = louder(cell[1], peak);
        changed = true;
    }
    if changed {
        state.update_floor();
    }
}

pub(super) fn flight_moments(
    segments: &[&FlightSegment],
    receivers: &Receivers,
    place: &PlaceAtmosphere,
) -> CellMoments {
    let least_scales = receivers.least_scales();
    let candidates = collect_candidates(segments, receivers, place, least_scales);
    let mut blocks: HashMap<u32, BlockMoments> = HashMap::new();
    // The blocks within the reach of the segment's box.
    let blocks_of = |from: f64, to: f64, margin: f64| {
        let cells = CELLS_PER_SIDE as f64;
        let low = ((from.min(to) - margin) * cells / BLOCK as f64).floor();
        let high = ((from.max(to) + margin) * cells / BLOCK as f64).floor();
        (low.max(0.0) as usize, high.min(BLOCKS as f64 - 1.0))
    };
    for candidate in &candidates {
        let [start_position, end_position] = candidate.ends;
        let (x0, x1) = (
            wrap_x(start_position.x - receivers.west),
            wrap_x(end_position.x - receivers.west),
        );
        let (y0, y1) = (
            start_position.y - receivers.north,
            end_position.y - receivers.north,
        );
        let (first_column, last_column) = blocks_of(x0, x1, candidate.reach_m / least_scales[0]);
        let (first_row, last_row) = blocks_of(y0, y1, candidate.reach_m / least_scales[1]);
        if last_column < first_column as f64 || last_row < first_row as f64 {
            continue;
        }
        for block_row in first_row..=last_row as usize {
            for block_column in first_column..=last_column as usize {
                evaluate_block(candidate, receivers, (block_row, block_column), &mut blocks);
            }
        }
    }
    let mut moments = CellMoments::new();
    for (block, state) in blocks {
        let (block_row, block_column) = (block as usize / BLOCKS, block as usize % BLOCKS);
        for (slot, cell) in state.cells.iter().enumerate() {
            if cell[1].is_some() {
                let row = block_row * BLOCK + slot / BLOCK;
                let column = block_column * BLOCK + slot % BLOCK;
                moments.push(((row * CELLS + column) as u32, *cell));
            }
        }
    }
    moments.sort_unstable_by_key(|(index, _)| *index);
    moments
}

/// The cells of a block row (cell k's centre `k * cell_m` metres east of the first's, the segment's
/// ends in the first cell's frame) whose distance to the segment can be within `reach_m`: where
/// the line of their centres crosses the segment's reach (a capsule, convex), widened by a metre
/// for the rounding of each cell's own distance, which then decides.
pub(super) fn columns_within(
    start: [f64; 2],
    end: [f64; 2],
    reach_m: f64,
    cell_m: f64,
) -> std::ops::Range<usize> {
    let reach = reach_m + 1.0;
    let mut span = (f64::INFINITY, f64::NEG_INFINITY);
    let mut widen = |low: f64, high: f64| {
        if low <= high {
            span = (span.0.min(low), span.1.max(high));
        }
    };
    for [x, y] in [start, end] {
        if y.abs() <= reach {
            let half = (reach * reach - y * y).sqrt();
            widen(x - half, x + half);
        }
    }
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let length = dx.hypot(dy);
    if length > 0.0 {
        // A point (start.x + x, 0) as seen from the start: (x, y) with y = -start.y. Within the
        // reach of the segment's line: |x uy - y ux| <= reach; between the perpendiculars at its
        // ends: 0 <= x ux + y uy <= length.
        let (ux, uy, y) = (dx / length, dy / length, -start[1]);
        let interval = |scale: f64, low: f64, high: f64| {
            if scale != 0.0 {
                let (a, b) = (low / scale, high / scale);
                (a.min(b), a.max(b))
            } else if low <= 0.0 && 0.0 <= high {
                (f64::NEG_INFINITY, f64::INFINITY)
            } else {
                (f64::INFINITY, f64::NEG_INFINITY)
            }
        };
        let across = interval(uy, -reach + y * ux, reach + y * ux);
        let along = interval(ux, -y * uy, length - y * uy);
        widen(
            start[0] + across.0.max(along.0),
            start[0] + across.1.min(along.1),
        );
    }
    if span.0 > span.1 {
        return 0..0;
    }
    let first = (span.0 / cell_m).ceil().max(0.0);
    let last = (span.1 / cell_m).floor().min(BLOCK as f64 - 1.0);
    if first > last {
        0..0
    } else {
        first as usize..last as usize + 1
    }
}

/// The horizontal distance (m) from the origin to a segment given in its frame.
pub(crate) fn horizontal_distance_m(start: [f64; 3], end: [f64; 3]) -> f64 {
    crate::geodesy::point_to_segment_2d([0.0, 0.0], [start[0], start[1]], [end[0], end[1]])
}
