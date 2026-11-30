//! Aircraft box energies, passing durations and flight-list bounds from the shared Doc 29 physics.
//!
//! A tile's aircraft boxes at the receiver: every box through the click-time equation
//! (`physics::doc29::boxes`), all of them; their linear SEL sums per period become period
//! energies (Leq), as the ground layers report.

use crate::aircraft::FlightPasses;
use physics::bands::{PERIOD_HOURS, PERIODS, energy, lden_energy};
use physics::doc29::atmosphere::receiver_impedance_db;
use physics::doc29::boxes::{
    AircraftBoxAtReceiver, BoxSel, PieceAtReceiver, box_pieces_at_receiver, box_sel_at_receiver,
    minimum_line_slant_m,
};
use physics::doc29::corrections::{INSTALLATION_CORRECTION_MAX_DB, SLOWEST_OWN_SPEED_KT};
use physics::doc29::npd::{class_anchor, lamax_rise_bound_db};
use physics::doc29::screening::{ReceiverHorizons, SCREENING_CEILING_ABOVE_GROUND_M};
use rayon::prelude::*;
use tiles::aircraft::{Aircraft, AircraftBox, BoxPlace, Group};
use tiles::geo::{LocalFrame, Mercator, TileId};

/// Aircraft within this horizontal distance of the receiver are heard (dev4's airborne reach;
/// the kernel has no cut of its own).
pub const AIRCRAFT_REACH_M: f64 = 16_000.0;

/// The receiver the boxes are heard at: click metres and altitude.
#[derive(Debug, Clone, Copy)]
pub struct AircraftReceiver {
    pub position: [f64; 2],
    pub altitude_m: f64,
}

/// Speed of a flight near the ground (m/s): 136 kt. The flights of a box keeping no piece pass
/// at it.
pub const FLIGHT_SPEED_M_S: f64 = 70.0;

/// What the flights heard are: wing-mounted jets (airliners), fuselage-mounted jets (regional and
/// business jets), propeller aircraft (Doc 29's engine installations) and helicopters.
pub const FLIGHT_KINDS: usize = 4;

/// One box at the receiver.
struct BoxAnswer {
    energy: [f64; PERIODS],
    /// The share of each period its flights are in it ([`box_passing`]).
    passing: [f64; PERIODS],
    /// The box's received Lden energy shared over the flight kinds.
    kinds: [f64; FLIGHT_KINDS],
    bound: Option<f64>,
    within_reach: bool,
}

const BEYOND_REACH: BoxAnswer = BoxAnswer {
    energy: [0.0; PERIODS],
    passing: [0.0; PERIODS],
    kinds: [0.0; FLIGHT_KINDS],
    bound: None,
    within_reach: false,
};

/// One tile's boxes at the receiver.
pub struct TileAnswer {
    /// Period energies (Leq, linear) summed over the boxes within reach.
    pub energy: [f64; PERIODS],
    /// The boxes' Lden energy per flight kind.
    pub kinds: [f64; FLIGHT_KINDS],
    /// The boxes' flights as passes.
    pub passes: FlightPasses,
    pub boxes: usize,
    /// Per box within reach that keeps pieces: its index and the most maximum level (dB) its
    /// pieces can reach at the receiver (Eq. 4-8a: Delta_I adds at most
    /// [`INSTALLATION_CORRECTION_MAX_DB`], Lambda only attenuates).
    pub lamax_bounds: Vec<(usize, f64)>,
}

/// Receivers a box's bound holds for: the rectangle `low`-`high` (frame metres) at altitudes from
/// the first to the second, one receiver being a rectangle of one point.
#[derive(Debug, Clone, Copy)]
pub struct ReceiverArea {
    pub low: [f64; 2],
    pub high: [f64; 2],
    pub altitudes_m: [f64; 2],
}

impl ReceiverArea {
    /// The bounding rectangle and altitude range of the supplied receiver positions.
    pub fn from_points(points: impl IntoIterator<Item = ([f64; 2], f64)>) -> Self {
        let mut area = Self {
            low: [f64::INFINITY; 2],
            high: [f64::NEG_INFINITY; 2],
            altitudes_m: [f64::INFINITY, f64::NEG_INFINITY],
        };
        for (position, altitude_m) in points {
            for (axis, value) in position.into_iter().enumerate() {
                area.low[axis] = area.low[axis].min(value);
                area.high[axis] = area.high[axis].max(value);
            }
            area.altitudes_m[0] = area.altitudes_m[0].min(altitude_m);
            area.altitudes_m[1] = area.altitudes_m[1].max(altitude_m);
        }
        area
    }

    fn of(receiver: AircraftReceiver) -> Self {
        ReceiverArea {
            low: receiver.position,
            high: receiver.position,
            altitudes_m: [receiver.altitude_m; 2],
        }
    }
}

/// The nearest a box's model, and its pieces where none reaches past it by more than an eighth of
/// its edge, can come to a receiver of `area` (m): its cell and slab widened by a quarter edge,
/// the first band down to any depth.
fn nearest_slant_m(record: &BoxPlace, tile: TileId, frame: &LocalFrame, area: ReceiverArea) -> f64 {
    let cells = f64::from(1u32 << (record.zoom - 12));
    let corner = |offset: f64| {
        frame.to_metres(Mercator {
            x: f64::from(tile.x) + (f64::from(record.cell[0]) + offset) / cells,
            y: f64::from(tile.y) + (f64::from(record.cell[1]) + offset) / cells,
        })
    };
    let (a, b) = (corner(0.0), corner(1.0));
    let margin = record.height_m / 4.0;
    let gap = |low: f64, high: f64, (from, to): (f64, f64)| {
        (low - margin - to).max(from - high - margin).max(0.0)
    };
    let east = gap(a[0].min(b[0]), a[0].max(b[0]), (area.low[0], area.high[0]));
    let north = gap(a[1].min(b[1]), a[1].max(b[1]), (area.low[1], area.high[1]));
    let floor = if record.clearance_m == 0.0 {
        f64::NEG_INFINITY
    } else {
        record.ground_m + record.clearance_m
    };
    let top = record.ground_m + record.clearance_m + record.height_m;
    let up = gap(floor, top, (area.altitudes_m[0], area.altitudes_m[1]));
    east.hypot(north).hypot(up)
}

/// The finest smooth-field slant of a box over `area`, zero where screening or reach can cut it.
pub fn minimum_box_slant_m(
    record: &AircraftBox,
    tile: TileId,
    frame: &LocalFrame,
    area: ReceiverArea,
) -> f64 {
    let midpoint = AircraftReceiver {
        position: std::array::from_fn(|axis| 0.5 * (area.low[axis] + area.high[axis])),
        altitude_m: 0.5 * (area.altitudes_m[0] + area.altitudes_m[1]),
    };
    let [east, north] = centroid_offset_m(record.place.centroid, tile, frame, midpoint);
    let centroid = [
        east,
        north,
        record.centroid_altitude_m - midpoint.altitude_m,
    ];
    let half_extent = [
        0.5 * (area.high[0] - area.low[0]),
        0.5 * (area.high[1] - area.low[1]),
        0.5 * (area.altitudes_m[1] - area.altitudes_m[0]),
    ];
    if record.centroid_altitude_m - record.place.ground_m < SCREENING_CEILING_ABOVE_GROUND_M
        || (east.abs() + half_extent[0]).hypot(north.abs() + half_extent[1]) > AIRCRAFT_REACH_M
    {
        return 0.0;
    }
    // The SEL depends on the extended line even when its piece is far away.
    [
        record.gradient - record.gradient_spread,
        record.gradient + record.gradient_spread,
    ]
    .into_iter()
    .map(|gradient| minimum_line_slant_m(centroid, record.axis_rad, gradient, half_extent))
    .fold(nearest_slant_m(&record.place, tile, frame, area), f64::min)
}

/// A box centroid's horizontal offset from the receiver, east and north (m).
pub(super) fn centroid_offset_m(
    centroid: [i16; 2],
    tile: TileId,
    frame: &LocalFrame,
    receiver: AircraftReceiver,
) -> [f64; 2] {
    let global = tile.global(centroid);
    let at = frame.metres_of_steps([global.x as f64, global.y as f64]);
    [at[0] - receiver.position[0], at[1] - receiver.position[1]]
}

pub(crate) fn box_at(
    record: &AircraftBox,
    horizontal_offset_m: [f64; 2],
    altitude_m: f64,
    horizons: &impl ReceiverHorizons,
    impedance_gain: f64,
) -> ([f64; PERIODS], BoxSel) {
    let sel = box_sel_at_receiver(
        &in_receiver_frame(record, horizontal_offset_m, altitude_m),
        horizons,
    );
    let impedance_gain = own_impedance_gain(record, impedance_gain);
    let energy: [f64; PERIODS] = std::array::from_fn(|period| {
        sel.sel_energy[period] * impedance_gain / (PERIOD_HOURS[period] * 3_600.0)
    });
    (energy, sel)
}

/// A box `horizontal_offset_m` east and north of a receiver at `altitude_m`.
pub(super) fn in_receiver_frame(
    record: &AircraftBox,
    [east_m, north_m]: [f64; 2],
    altitude_m: f64,
) -> AircraftBoxAtReceiver<'_> {
    AircraftBoxAtReceiver {
        centroid_m: [east_m, north_m, record.centroid_altitude_m - altitude_m],
        axis_rad: record.axis_rad,
        gradient: record.gradient,
        gradient_spread: record.gradient_spread,
        piece_length_m: record.piece_length_m,
        levels_db: &record.energy_db,
        tail_levels_db: &record.tail_energy_db,
        lg_scaled_distance: &record.lg_scaled_distance,
        installation_shares: record.installation_shares,
        ground_m: record.place.ground_m - altitude_m,
    }
}

/// The receiver's impedance gain as a box takes it: a helicopter's curves hold their own.
fn own_impedance_gain(record: &AircraftBox, impedance_gain: f64) -> f64 {
    match record.place.group {
        Group::FixedWing => impedance_gain,
        Group::Helicopter => 1.0,
    }
}

/// Each average piece of the tile's boxes within the aircraft reach of the receiver, before its
/// horizons are asked (the map's sums by direction, `paint/src/flight_directions.rs`), with its
/// energy per period and the share of each period it is in progress as [`tile_flight_passes`]
/// takes a box's with `weight` at its horizontal distance, a half of its box's where the box is
/// read as two pieces.
pub fn tile_flight_pieces(
    aircraft: &Aircraft<'_>,
    tile: TileId,
    frame: &LocalFrame,
    receiver: AircraftReceiver,
    weight: &dyn Fn(f64) -> f64,
    visit: &mut dyn FnMut(PieceAtReceiver, [f64; PERIODS]),
) {
    let mut one = |_, p, ps| visit(p, ps);
    tile_flight_pieces_many(aircraft, tile, frame, &[receiver], 1, weight, &mut one);
}

/// As [`tile_flight_pieces`], evaluated across a batch (`receivers.len() <= 16`, bit `i` of
/// `active_mask` set when receiver `i` hears `tile`) so each box decodes once in exact box order.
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

/// The share of each period a box's flights are in it: the period's flights a day over its
/// seconds times a flight's time in the box, the cell's and slab's mean chord along the flights'
/// axis (the box's volume over its shadow along them, the mean of its two average pieces' at the
/// gradient less and plus its spread, as its energy is read) over their ground speed, the
/// harmonic mean of the kept pieces' (a piece too slow for a speed of its own passes at its
/// class's NPD reference speed, as its exposure was read). `tile_m`: a tile's edges east and
/// north.
pub fn box_passing(
    aircraft: &Aircraft<'_>,
    record: &AircraftBox,
    tile_m: [f64; 2],
) -> [f64; PERIODS] {
    let place = &record.place;
    let cells = f64::from(1u32 << (place.zoom - 12));
    let [east_m, north_m] = tile_m.map(|edge_m| edge_m / cells);
    let up_m = place.height_m.max(1.0);
    let (sin, cos) = record.axis_rad.sin_cos();
    let level_shadow = cos.abs() * north_m * up_m + sin.abs() * east_m * up_m;
    let chord_m = [-1.0, 1.0]
        .map(|side| {
            let gradient = record.gradient + side * record.gradient_spread;
            east_m * north_m * up_m / (level_shadow + gradient.abs() * east_m * north_m)
        })
        .iter()
        .sum::<f64>()
        / 2.0;
    let pieces = usize::from(place.piece_count);
    let seconds_per_metre = if pieces == 0 {
        1.0 / FLIGHT_SPEED_M_S
    } else {
        (0..pieces)
            .map(|k| {
                let piece = aircraft.piece(place, k);
                let speed_kt = if piece.speed_kt > SLOWEST_OWN_SPEED_KT {
                    piece.speed_kt
                } else {
                    class_anchor(usize::from(piece.class)).v_ref_kt
                };
                3_600.0 / (speed_kt * 1_852.0)
            })
            .sum::<f64>()
            / pieces as f64
    };
    std::array::from_fn(|period| {
        record.flights_per_day[period] / (PERIOD_HOURS[period] * 3_600.0)
            * chord_m
            * seconds_per_metre
    })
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

/// The nearest a box's kept pieces come to a receiver of `area` (m): the gap between the area and
/// each piece's bounding box. A piece reaches past its box as far as its flight's sampling carried
/// it (r064: up to two edges from the centroid), so its own ends bound it, not the box.
fn nearest_piece_slant_m(
    aircraft: &Aircraft<'_>,
    record: &BoxPlace,
    tile: TileId,
    frame: &LocalFrame,
    area: ReceiverArea,
) -> f64 {
    let gap = |low: f64, high: f64, (from, to): (f64, f64)| (low - to).max(from - high).max(0.0);
    (0..usize::from(record.piece_count))
        .map(|k| {
            let piece = aircraft.piece(record, k);
            let [a, b] = piece.ends.map(|end| {
                let global = tile.global(end);
                frame.metres_of_steps([global.x as f64, global.y as f64])
            });
            let [low, high] = piece.altitudes_m;
            let east = gap(a[0].min(b[0]), a[0].max(b[0]), (area.low[0], area.high[0]));
            let north = gap(a[1].min(b[1]), a[1].max(b[1]), (area.low[1], area.high[1]));
            let up = gap(
                low.min(high),
                low.max(high),
                (area.altitudes_m[0], area.altitudes_m[1]),
            );
            east.hypot(north).hypot(up)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The most maximum level (dB) a box's kept pieces can reach at a receiver of `area` (Eq. 4-8a:
/// Delta_I adds at most [`INSTALLATION_CORRECTION_MAX_DB`], Lambda only attenuates); `None` for a
/// box keeping none. Its pieces' nearest is its cell's and slab's, or where a piece reaches past
/// them (1.4 % of r064's boxes, by a climb through the slab mostly) their own. `impedance_db` is
/// the receivers' elevations' at most, which helicopters do not take.
fn lamax_bound(
    aircraft: &Aircraft<'_>,
    (tile, index): (TileId, usize),
    record: &BoxPlace,
    frame: &LocalFrame,
    area: ReceiverArea,
    impedance_db: f64,
) -> Option<f64> {
    (record.piece_count > 0).then(|| {
        let nearest_m = if aircraft.box_reaches_past(index) {
            nearest_piece_slant_m(aircraft, record, tile, frame, area)
        } else {
            nearest_slant_m(record, tile, frame, area)
        };
        record.loudest_lamax_db
            + lamax_rise_bound_db(nearest_m)
            + INSTALLATION_CORRECTION_MAX_DB
            + match record.group {
                Group::FixedWing => impedance_db,
                Group::Helicopter => 0.0,
            }
    })
}

/// Box `index` of a tile within the aircraft reach of the receiver and keeping pieces: its pieces'
/// [`lamax_bound`] there (`impedance_db` the receiver's elevation's), what the loudest flights are
/// searched by, without the box's energy.
pub fn box_lamax_bound(
    aircraft: &Aircraft<'_>,
    (tile, index): (TileId, usize),
    frame: &LocalFrame,
    receiver: AircraftReceiver,
    impedance_db: f64,
) -> Option<f64> {
    let [east_m, north_m] = centroid_offset_m(aircraft.box_centroid(index), tile, frame, receiver);
    if east_m.hypot(north_m) > AIRCRAFT_REACH_M {
        return None;
    }
    let area = ReceiverArea::of(receiver);
    lamax_bound(
        aircraft,
        (tile, index),
        &aircraft.box_place(index),
        frame,
        area,
        impedance_db,
    )
}

/// Box `index`'s [`lamax_bound`] over every receiver of `area`, whose elevations' impedance is at
/// most `impedance_db`: at least its bound at any of them.
pub fn box_lamax_bound_over(
    aircraft: &Aircraft<'_>,
    (tile, index): (TileId, usize),
    frame: &LocalFrame,
    area: ReceiverArea,
    impedance_db: f64,
) -> Option<f64> {
    lamax_bound(
        aircraft,
        (tile, index),
        &aircraft.box_place(index),
        frame,
        area,
        impedance_db,
    )
}

/// The boxes of one tile at the receiver.
pub fn tile_energy(
    aircraft: &Aircraft<'_>,
    tile: TileId,
    frame: &LocalFrame,
    receiver: AircraftReceiver,
    horizons: &(impl ReceiverHorizons + Sync),
) -> TileAnswer {
    // The NPD curves at the receiver's elevation (Doc 29 4.2.1); helicopters carry no impedance.
    let impedance_db = receiver_impedance_db(receiver.altitude_m);
    let impedance_gain = energy(impedance_db);
    let tile_m = [frame.east_m_per_unit, frame.north_m_per_unit];
    let per_box: Vec<BoxAnswer> = (0..aircraft.box_count())
        .into_par_iter()
        .with_min_len(1_024)
        .map(|index| {
            let record = aircraft.aircraft_box(index);
            let horizontal_offset_m =
                centroid_offset_m(record.place.centroid, tile, frame, receiver);
            let within_reach =
                horizontal_offset_m[0].hypot(horizontal_offset_m[1]) <= AIRCRAFT_REACH_M;
            if !within_reach {
                return BEYOND_REACH;
            }
            let (energy, sel) = box_at(
                &record,
                horizontal_offset_m,
                receiver.altitude_m,
                horizons,
                impedance_gain,
            );
            let passing = box_passing(aircraft, &record, tile_m);
            let bound = lamax_bound(
                aircraft,
                (tile, index),
                &record.place,
                frame,
                ReceiverArea::of(receiver),
                impedance_db,
            );
            // Each period's Lden energy by that period's installation mix.
            let kinds = std::array::from_fn(|kind| {
                (0..PERIODS)
                    .map(|period| {
                        let mut alone = [0.0; PERIODS];
                        alone[period] = energy[period];
                        let share = match (record.place.group, kind) {
                            (Group::FixedWing, 0..=2) => sel.installation_fractions[period][kind],
                            (Group::Helicopter, 3) => 1.0,
                            _ => 0.0,
                        };
                        share * lden_energy(&alone)
                    })
                    .sum()
            });
            BoxAnswer {
                energy,
                passing,
                kinds,
                bound,
                within_reach: true,
            }
        })
        .collect();
    let mut answer = TileAnswer {
        energy: [0.0; PERIODS],
        kinds: [0.0; FLIGHT_KINDS],
        passes: FlightPasses::default(),
        boxes: 0,
        lamax_bounds: Vec::new(),
    };
    for (index, heard) in per_box.iter().enumerate() {
        for period in 0..PERIODS {
            answer.energy[period] += heard.energy[period];
            answer
                .passes
                .add_pass(period, heard.energy[period], heard.passing[period]);
        }
        for (kind, part) in answer.kinds.iter_mut().zip(heard.kinds) {
            *kind += part;
        }
        answer.boxes += usize::from(heard.within_reach);
        if let Some(bound) = heard.bound {
            answer.lamax_bounds.push((index, bound));
        }
    }
    answer
}

/// Exact per-receiver tile aircraft totals for a building's façade receivers: decodes each box,
/// transforms its centroid and computes `box_passing` once, then evaluates exact `box_at` with
/// every receiver's own `horizons`.
pub struct ReceiverTileEnergy {
    pub energy: [f64; PERIODS],
    pub kinds: [f64; FLIGHT_KINDS],
    pub passes: FlightPasses,
    pub boxes: usize,
}

impl Default for ReceiverTileEnergy {
    fn default() -> Self {
        Self {
            energy: [0.0; PERIODS],
            kinds: [0.0; FLIGHT_KINDS],
            passes: FlightPasses::default(),
            boxes: 0,
        }
    }
}

pub fn tile_energy_many(
    aircraft: &Aircraft<'_>,
    tile: TileId,
    frame: &LocalFrame,
    receivers: &[AircraftReceiver],
    horizons: &[impl ReceiverHorizons + Sync],
) -> Vec<ReceiverTileEnergy> {
    let count = receivers.len();
    if count == 0 || aircraft.box_count() == 0 {
        return (0..count).map(|_| ReceiverTileEnergy::default()).collect();
    }
    let area = ReceiverArea::from_points(receivers.iter().map(|r| (r.position, r.altitude_m)));
    let impedance_gains: Vec<f64> = receivers
        .iter()
        .map(|r| energy(receiver_impedance_db(r.altitude_m)))
        .collect();
    let tile_m = [frame.east_m_per_unit, frame.north_m_per_unit];
    const CHUNK: usize = 2_048;
    let total_boxes = aircraft.box_count();
    let chunks: Vec<Vec<ReceiverTileEnergy>> = (0..total_boxes.div_ceil(CHUNK))
        .into_par_iter()
        .map(|chunk_idx| {
            let start = chunk_idx * CHUNK;
            let end = (start + CHUNK).min(total_boxes);
            let mut local: Vec<ReceiverTileEnergy> =
                (0..count).map(|_| ReceiverTileEnergy::default()).collect();
            for index in start..end {
                let centroid = aircraft.box_centroid(index);
                let global = tile.global(centroid);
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
                let record = aircraft.aircraft_box(index);
                let passing = box_passing(aircraft, &record, tile_m);
                let group = record.place.group;
                for rx in 0..count {
                    let offset = [
                        box_xy[0] - receivers[rx].position[0],
                        box_xy[1] - receivers[rx].position[1],
                    ];
                    if offset[0].hypot(offset[1]) > AIRCRAFT_REACH_M {
                        continue;
                    }
                    let (energy, sel) = box_at(
                        &record,
                        offset,
                        receivers[rx].altitude_m,
                        &horizons[rx],
                        impedance_gains[rx],
                    );
                    let slot = &mut local[rx];
                    slot.boxes += 1;
                    for period in 0..PERIODS {
                        let e = energy[period];
                        slot.energy[period] += e;
                        slot.passes.add_pass(period, e, passing[period]);
                    }
                    for kind in 0..FLIGHT_KINDS {
                        let mut ksum = 0.0;
                        for period in 0..PERIODS {
                            let mut alone = [0.0; PERIODS];
                            alone[period] = energy[period];
                            let share = match (group, kind) {
                                (Group::FixedWing, 0..=2) => {
                                    sel.installation_fractions[period][kind]
                                }
                                (Group::Helicopter, 3) => 1.0,
                                _ => 0.0,
                            };
                            ksum += share * lden_energy(&alone);
                        }
                        slot.kinds[kind] += ksum;
                    }
                }
            }
            local
        })
        .collect();
    let mut out: Vec<ReceiverTileEnergy> =
        (0..count).map(|_| ReceiverTileEnergy::default()).collect();
    for chunk in chunks {
        for (dst, src) in out.iter_mut().zip(chunk) {
            dst.boxes += src.boxes;
            for p in 0..PERIODS {
                dst.energy[p] += src.energy[p];
            }
            dst.passes.add(&src.passes);
            for k in 0..FLIGHT_KINDS {
                dst.kinds[k] += src.kinds[k];
            }
        }
    }
    out
}

/// Top-10 flight LAmax bounds for one tile at a single receiver without re-evaluating box energies.
pub fn tile_lamax_bounds(
    aircraft: &Aircraft<'_>,
    tile: TileId,
    frame: &LocalFrame,
    receiver: AircraftReceiver,
) -> Vec<(usize, f64)> {
    let impedance_db = receiver_impedance_db(receiver.altitude_m);
    let area = ReceiverArea::of(receiver);
    (0..aircraft.box_count())
        .into_par_iter()
        .with_min_len(1_024)
        .filter_map(|index| {
            let offset = centroid_offset_m(aircraft.box_centroid(index), tile, frame, receiver);
            if offset[0].hypot(offset[1]) > AIRCRAFT_REACH_M {
                return None;
            }
            let place = aircraft.box_place(index);
            lamax_bound(aircraft, (tile, index), &place, frame, area, impedance_db)
                .map(|bound| (index, bound))
        })
        .collect()
}
