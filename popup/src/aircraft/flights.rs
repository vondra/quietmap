//! The loudest flights and their received spectrum from kept aircraft-box pieces, using Doc 29.
//!
//! The loudest flights of a click (as dev4 lists them): the pieces the loudest boxes kept, each
//! computed exactly with the kernel at the receiver; a flight's Lmax is the loudest maximum level
//! of its pieces (Doc 29 Eq. 4-8a), and the list is ranked by it as dev4 ranks it (a flight's SEL
//! sums only the pieces kept, so it would rank flights by what happened to be kept).

use super::boxes::AircraftReceiver;
use physics::bands::energy;
use physics::doc29::atmosphere::{
    PlaceAtmosphere, SHIFT_DISTANCES, SPECTRUM_DISTANCE_M, THIRD_OCTAVES, class_spectrum_energy_at,
};
use physics::doc29::corrections::speed_correction_db;
use physics::doc29::helicopters::helicopter_levels;
use physics::doc29::npd::{class_anchor, is_helicopter_class};
use physics::doc29::profiles_generated::FALLBACK_NOISE_CLASS;
use physics::doc29::screening::ReceiverHorizons;
use physics::doc29::segment::{
    SegmentEmission, SegmentGeometry, closest_points, receiver_impedance_for_db,
    receiver_lmax_above_db, segment_sel_at_receiver,
};
use physics::doc29::thrust::PowerBracket;
use physics::loudness::{A_WEIGHTING_DB, OCTAVE_START};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use tiles::aircraft::{Aircraft, FlightPiece};
use tiles::geo::{LocalFrame, TileId};

/// Flights listed per click (dev4 lists ten).
pub const FLIGHTS_SHOWN: usize = 10;

/// One listed flight.
#[derive(Debug, Clone, PartialEq)]
pub struct LoudFlight {
    pub icao: u32,
    pub callsign: String,
    pub type_designator: String,
    /// The noise class it flies (Stage 1 decides it once a flight; its spectrum in the Nden).
    pub class: usize,
    pub start_unix: u32,
    pub period: u8,
    /// The flight's SEL at the receiver (dB), summed over its computed pieces only.
    pub sel_db: f64,
    /// Its loudest maximum level (dB) and where: horizontal distance and altitude above the
    /// receiver.
    pub lmax_db: f64,
    pub closest_m: f64,
    pub altitude_m: f64,
    /// Its line on the map near the click ([`super::tracks`]): points as latitude and longitude
    /// (deg); the final answer's only.
    pub track: Vec<Vec<[f64; 2]>>,
}

/// The flights' received spectrum for the loudness (unweighted third-octave energies up to a
/// constant): the listed flights' spectral classes at their slants in the place's air
/// (`rates_db_per_m`), each by its sound exposure, as their energy adds (one loud light aircraft
/// among airliners no longer lends them its spectrum). A helicopter, which Doc 29 gives none, takes
/// the fallback class's, as do the flights where none is listed, so their energy always keeps a
/// spectrum.
pub fn heard_spectrum_energy(
    listed: &[LoudFlight],
    rates_db_per_m: &[f64; THIRD_OCTAVES],
) -> [f64; THIRD_OCTAVES] {
    let fallback = usize::from(FALLBACK_NOISE_CLASS);
    let spectrum = |class: usize, slant_m: f64| {
        class_spectrum_energy_at(class, slant_m, rates_db_per_m)
            .or_else(|| class_spectrum_energy_at(fallback, slant_m, rates_db_per_m))
            .expect("the fallback class has a spectrum")
    };
    if listed.is_empty() {
        return spectrum(fallback, SPECTRUM_DISTANCE_M);
    }
    let weighting = std::array::from_fn::<_, THIRD_OCTAVES, _>(|n| {
        energy(A_WEIGHTING_DB[n + OCTAVE_START - 1])
    });
    let mut spectrum_energy = [0.0; THIRD_OCTAVES];
    for flight in listed {
        let own = spectrum(flight.class, flight.closest_m.hypot(flight.altitude_m));
        // Its shape set to its A-weighted sound exposure.
        let a_weighted: f64 = own
            .iter()
            .zip(weighting)
            .map(|(value, weight)| value * weight)
            .sum();
        let scale = energy(flight.sel_db) / a_weighted;
        for (total, value) in spectrum_energy.iter_mut().zip(own) {
            *total += scale * value;
        }
    }
    spectrum_energy
}

/// The list's order: the most Lmax first, then the earliest, then by address.
fn listed_first(a: &LoudFlight, b: &LoudFlight) -> Ordering {
    b.lmax_db
        .total_cmp(&a.lmax_db)
        .then(a.start_unix.cmp(&b.start_unix))
        .then(a.icao.cmp(&b.icao))
}

/// `listed` kept the first ten flights by [`listed_first`] as the flight `key` is read or its Lmax
/// rises: a listed flight only moves up within the ten, another enters in place of the last once
/// it comes before it.
fn keep_listed(
    listed: &mut Vec<(u32, u32)>,
    flights: &HashMap<(u32, u32), LoudFlight>,
    key: (u32, u32),
) {
    if listed.contains(&key) {
        return;
    }
    if listed.len() < FLIGHTS_SHOWN {
        listed.push(key);
        return;
    }
    let last = (0..listed.len())
        .max_by(|&a, &b| listed_first(&flights[&listed[a]], &flights[&listed[b]]))
        .expect("ten listed");
    if listed_first(&flights[&key], &flights[&listed[last]]).is_lt() {
        listed[last] = key;
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

/// The kernel's emission of a stored piece of a flight with `designator`, in the atmosphere of
/// `place`.
fn emission_of(piece: &FlightPiece, designator: &str, place: &PlaceAtmosphere) -> SegmentEmission {
    let class = usize::from(piece.class);
    let anchor = class_anchor(class);
    let departure = piece.flags & 1 != 0;
    let descent = piece.flags & 2 != 0;
    SegmentEmission {
        class,
        departure,
        power: PowerBracket::from_code(piece.power_code),
        installation: anchor.installation,
        speed_correction_db: speed_correction_db(anchor.v_ref_kt, piece.speed_kt),
        helicopter_correction_db: if is_helicopter_class(class) {
            helicopter_levels(designator).correction_db(departure, descent)
        } else {
            0.0
        },
        atmosphere_shift_db: [0.0; SHIFT_DISTANCES],
    }
    .in_atmosphere(place)
}

/// Per flight (keyed by address and start) its loudest piece and, listed, its summed SEL.
pub struct FlightTotals {
    flights: HashMap<(u32, u32), LoudFlight>,
    /// The listed flights, the first ten by [`listed_first`], kept as pieces are read: the list's
    /// entry level at each chunk of the search without sorting every flight read.
    listed: Vec<(u32, u32)>,
    /// Every piece read, in the order read, for the listed flights' SEL ([`Self::sum_listed`]):
    /// screening is deferred too, using the receiver's complete horizon; nine in ten pieces are of
    /// flights never listed (Lleida's light squares, 2026-10-25).
    pieces: Vec<PieceRead>,
    /// Pieces read per box: all it keeps, or fewer (the benchmark's trials).
    pieces_per_box: usize,
    /// The receiver's yearly atmosphere, as the boxes' pieces were summed in theirs.
    place: PlaceAtmosphere,
}

impl Default for FlightTotals {
    fn default() -> Self {
        FlightTotals::reading(usize::MAX)
    }
}

impl FlightTotals {
    /// Totals reading at most `pieces_per_box` kept pieces (the loudest) of a box.
    pub fn reading(pieces_per_box: usize) -> Self {
        FlightTotals {
            flights: HashMap::new(),
            listed: Vec::with_capacity(FLIGHTS_SHOWN),
            pieces: Vec::new(),
            pieces_per_box,
            place: PlaceAtmosphere::model(),
        }
    }

    /// The totals in the atmosphere of a place with octave-band absorption `alpha_db_per_km`.
    pub fn in_atmosphere(self, alpha_db_per_km: &[f64; physics::bands::BANDS]) -> Self {
        FlightTotals {
            place: PlaceAtmosphere::new(alpha_db_per_km),
            ..self
        }
    }

    /// The Lmax a flight must exceed to enter the list: its last one's, or -inf while it is
    /// short.
    pub fn entry_lmax_db(&self) -> f64 {
        if self.listed.len() < FLIGHTS_SHOWN {
            return f64::NEG_INFINITY;
        }
        (self.listed.iter())
            .map(|key| self.flights[key].lmax_db)
            .min_by(f64::total_cmp)
            .expect("ten listed")
    }

    /// Reads the pieces of boxes `boxes` (indices into `aircraft`) of `tile`: maxima that can enter
    /// the list, with every piece's screened SEL left for [`Self::sum_listed`]. The entry level
    /// only rises, so a piece below this chunk's entry cannot lead a flight that is listed later.
    pub fn add_boxes(
        &mut self,
        aircraft: &Aircraft<'_>,
        tile: TileId,
        boxes: &[usize],
        frame: &LocalFrame,
        receiver: AircraftReceiver,
        entry_lmax_db: f64,
    ) {
        for &index in boxes {
            let record = aircraft.box_place(index);
            let count = usize::from(record.piece_count).min(self.pieces_per_box);
            for k in 0..count {
                let piece = aircraft.piece(&record, k);
                let flight = aircraft.flight(piece.flight as usize);
                let designator = text(&flight.type_designator);
                let emission = emission_of(&piece, &designator, &self.place);
                let point = |end: usize| {
                    let global = tile.global(piece.ends[end]);
                    let [east, north] = frame.metres_of_steps([global.x as f64, global.y as f64]);
                    [
                        east - receiver.position[0],
                        north - receiver.position[1],
                        piece.altitudes_m[end] - receiver.altitude_m,
                    ]
                };
                let geometry = SegmentGeometry {
                    start_m: point(0),
                    end_m: point(1),
                    ground_under_start_m: record.ground_m - receiver.altitude_m,
                    ground_under_end_m: record.ground_m - receiver.altitude_m,
                };
                let points = closest_points(geometry.start_m, geometry.end_m);
                let closest = points.on_segment_m;
                let lateral = closest[0].hypot(closest[1]);
                let key = (flight.icao, flight.start_unix);
                self.read_piece(
                    || LoudFlight {
                        icao: flight.icao,
                        callsign: text(&flight.callsign),
                        type_designator: designator.clone(),
                        class: usize::from(piece.class),
                        start_unix: flight.start_unix,
                        period: piece.period,
                        sel_db: f64::NEG_INFINITY,
                        lmax_db: f64::NEG_INFINITY,
                        closest_m: lateral,
                        altitude_m: closest[2],
                        track: Vec::new(),
                    },
                    |floor_db| {
                        receiver_lmax_above_db(
                            &emission,
                            &points,
                            receiver.altitude_m,
                            floor_db.max(entry_lmax_db),
                        )
                    },
                    (lateral, closest[2]),
                    PieceRead {
                        flight: key,
                        emission,
                        geometry,
                    },
                );
            }
        }
    }

    /// One piece read of its flight (made by `new` at the flight's first), its maximum computed
    /// against the flight's current maximum, at `closest` (horizontal distance and height).
    fn read_piece(
        &mut self,
        new: impl FnOnce() -> LoudFlight,
        maximum: impl FnOnce(f64) -> Option<f64>,
        closest: (f64, f64),
        piece: PieceRead,
    ) {
        let entry = self.flights.entry(piece.flight);
        let first = matches!(entry, Entry::Vacant(_));
        let flight = entry.or_insert_with(new);
        if let Some(lmax_db) = maximum(flight.lmax_db) {
            let rises = lmax_db > flight.lmax_db;
            if rises {
                (flight.lmax_db, flight.closest_m, flight.altitude_m) =
                    (lmax_db, closest.0, closest.1);
            }
            if first || rises {
                keep_listed(&mut self.listed, &self.flights, piece.flight);
            }
        }
        self.pieces.push(piece);
    }

    /// The listed flights' SEL: each sums every piece of it read, in the order read, at a receiver
    /// at `altitude_m`, using the same complete horizon for every piece and every ring.
    pub fn sum_listed(&mut self, altitude_m: f64, horizons: &impl ReceiverHorizons) {
        let mut sums = [f64::NEG_INFINITY; FLIGHTS_SHOWN];
        for piece in &self.pieces {
            let Some(at) = self.listed.iter().position(|&key| key == piece.flight) else {
                continue;
            };
            let sel = segment_sel_at_receiver(&piece.emission, &piece.geometry, horizons);
            let impedance_db = receiver_impedance_for_db(&piece.emission, altitude_m);
            sums[at] = 10.0 * (energy(sums[at]) + energy(sel.sel_db + impedance_db)).log10();
        }
        for (key, sel_db) in self.listed.iter().zip(sums) {
            self.flights
                .get_mut(key)
                .expect("a listed flight was read")
                .sel_db = sel_db;
        }
    }

    /// The listed flights, first to last, their SEL summed by [`Self::sum_listed`].
    pub fn loudest(&self) -> Vec<LoudFlight> {
        let mut listed: Vec<&LoudFlight> =
            self.listed.iter().map(|key| &self.flights[key]).collect();
        listed.sort_by(|a, b| listed_first(a, b));
        listed.into_iter().cloned().collect()
    }
}

/// A piece read, for its flight's SEL once listed ([`FlightTotals::sum_listed`]).
struct PieceRead {
    flight: (u32, u32),
    emission: SegmentEmission,
    geometry: SegmentGeometry,
}

#[cfg(test)]
#[path = "flights_tests.rs"]
mod tests;
