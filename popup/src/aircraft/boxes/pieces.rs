//! A tile's boxes as the map sums them: each box's average pieces and its passes at a batch of
//! receivers (`paint/src/flight_directions.rs`, `paint/src/flights.rs`).

use super::*;

/// Each average piece of the tile's boxes within the aircraft reach of each receiver of a batch
/// (`receivers.len() <= 16`, bit `i` of `active_mask` set when receiver `i` hears `tile`), before
/// its horizons are asked (the map's sums by direction, `paint/src/flight_directions.rs`), with its
/// energy per period and the share of each period it is in progress as [`tile_flight_passes`]
/// takes a box's with `weight` at its horizontal distance, a half of its box's where the box is
/// read as two pieces. Each box decodes once, in box order.
pub fn tile_flight_pieces_many(
    aircraft: &Aircraft<'_>,
    tile: TileId,
    frame: &LocalFrame,
    receivers: &[AircraftReceiver],
    active_mask: u16,
    weight: &dyn Fn(f64) -> f64,
    visit: &mut dyn FnMut(usize, PieceAtReceiver, [f64; PERIODS]),
) {
    let valid = if receivers.len() >= 16 {
        u16::MAX
    } else {
        (1u16 << receivers.len()) - 1
    };
    let active_mask = active_mask & valid;
    let imp_gains: [f64; 16] = std::array::from_fn(|i| {
        if active_mask & (1u16 << i) != 0 {
            energy(receiver_impedance_db(receivers[i].altitude_m))
        } else {
            0.0
        }
    });
    let tile_m = [frame.east_m_per_unit, frame.north_m_per_unit];
    for index in 0..aircraft.box_count() {
        let g = tile.global(aircraft.box_centroid(index));
        let xy = frame.metres_of_steps([g.x as f64, g.y as f64]);
        let (mut offsets, mut shares, mut hit_mask, mut m) =
            ([[0.0; 2]; 16], [0.0; 16], 0u16, active_mask);
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            let p = receivers[i].position;
            let off = [xy[0] - p[0], xy[1] - p[1]];
            let dist = off[0].hypot(off[1]);
            let share = if dist > AIRCRAFT_REACH_M {
                0.0
            } else {
                weight(dist)
            };
            if share > 0.0 || share.is_nan() {
                (offsets[i], shares[i]) = (off, share);
                hit_mask |= 1u16 << i;
            }
        }
        if hit_mask == 0 {
            continue;
        }
        let record = aircraft.aircraft_box(index);
        let raw_passing = box_passing(aircraft, &record, tile_m);
        let mut rem = hit_mask;
        while rem != 0 {
            let i = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            let imp = own_impedance_gain(&record, imp_gains[i]);
            let alt = receivers[i].altitude_m;
            let (lo, hi) = box_pieces_at_receiver(&in_receiver_frame(&record, offsets[i], alt));
            let part = if hi.is_some() {
                0.5 * shares[i]
            } else {
                shares[i]
            };
            let passing = raw_passing.map(|p| part * p);
            let scale = PERIOD_HOURS.map(|h| part * imp / (h * 3_600.0));
            for piece in std::iter::once(lo).chain(hi) {
                visit(i, piece.scaled(scale), passing);
            }
        }
    }
}

/// Selected boxes of one tile within the aircraft reach, each weighed by `weight` at its
/// horizontal distance (a lattice of the map, `paint/src/flight_boxes.rs`): their energy per
/// period and their passes. A box's weight takes its energy and its passing share alike, so its
/// passes keep their level.
pub fn tile_flight_passes(
    aircraft: &Aircraft<'_>,
    tile: TileId,
    frame: &LocalFrame,
    receiver: AircraftReceiver,
    horizons: &impl ReceiverHorizons,
    (indices, weight, reach_m): (impl Iterator<Item = usize>, &dyn Fn(f64) -> f64, f64),
) -> ([f64; PERIODS], FlightPasses) {
    let heard = |distance_m: f64| distance_m <= reach_m.min(AIRCRAFT_REACH_M);
    let impedance_gain = energy(receiver_impedance_db(receiver.altitude_m));
    let tile_m = [frame.east_m_per_unit, frame.north_m_per_unit];
    let mut total = ([0.0; PERIODS], FlightPasses::default());
    for index in indices {
        // Reject out-of-reach centroids before decoding their spectra.
        let centroid = aircraft.box_centroid(index);
        let [east_m, north_m] = centroid_offset_m(centroid, tile, frame, receiver);
        let distance = east_m.hypot(north_m);
        let share = if heard(distance) {
            weight(distance)
        } else {
            0.0
        };
        if share <= 0.0 {
            continue;
        }
        let record = aircraft.aircraft_box(index);
        let (energy, _) = box_at(
            &record,
            [east_m, north_m],
            receiver.altitude_m,
            horizons,
            impedance_gain,
        );
        let passing = box_passing(aircraft, &record, tile_m);
        for period in 0..PERIODS {
            total.0[period] += share * energy[period];
            (total.1).add_pass(period, share * energy[period], share * passing[period]);
        }
    }
    total
}
