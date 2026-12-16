//! What bounds a box at a receiver: its nearest slant and the most maximum level its flights can
//! reach there, for the loudest flights' search and the sampled walls.

use super::*;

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

    /// One receiver as an area of one point.
    pub(super) fn of(receiver: AircraftReceiver) -> Self {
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
pub(super) fn lamax_bound(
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

/// The LAmax bound of every box of one tile at a single receiver without re-evaluating box energies.
pub(crate) fn tile_lamax_bounds(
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
