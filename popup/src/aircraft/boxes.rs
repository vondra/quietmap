//! Aircraft box energies, passing durations and flight-list bounds from the shared Doc 29 physics.
//!
//! A tile's aircraft boxes at the receiver: every box through the click-time equation
//! (`physics::doc29::boxes`), all of them; their linear SEL sums per period become period
//! energies (Leq), as the ground layers report. What bounds a box is in `bounds`, the pieces the
//! map sums by direction in `pieces`.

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

mod bounds;
mod pieces;

use bounds::lamax_bound;
pub(crate) use bounds::tile_lamax_bounds;
pub use bounds::{ReceiverArea, box_lamax_bound, box_lamax_bound_over, minimum_box_slant_m};
pub use pieces::{tile_flight_passes, tile_flight_pieces_many};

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

/// A box's Lden energy by flight kind: each period's by that period's installation mix for a fixed
/// wing's box (`fractions`), all of it helicopters' for a helicopter's.
pub(crate) fn flight_kind_energies(
    group: Group,
    energy: &[f64; PERIODS],
    fractions: &[[f64; 3]; PERIODS],
) -> [f64; FLIGHT_KINDS] {
    let period_lden: [f64; PERIODS] = std::array::from_fn(|period| {
        let mut alone = [0.0; PERIODS];
        alone[period] = energy[period];
        lden_energy(&alone)
    });
    std::array::from_fn(|kind| {
        (0..PERIODS)
            .map(|period| {
                let share = match (group, kind) {
                    (Group::FixedWing, 0..=2) => fractions[period][kind],
                    (Group::Helicopter, 3) => 1.0,
                    _ => 0.0,
                };
                share * period_lden[period]
            })
            .sum()
    })
}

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
            let kinds =
                flight_kind_energies(record.place.group, &energy, &sel.installation_fractions);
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
                    let kinds = flight_kind_energies(group, &energy, &sel.installation_fractions);
                    for (sum, kind) in slot.kinds.iter_mut().zip(kinds) {
                        *sum += kind;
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
