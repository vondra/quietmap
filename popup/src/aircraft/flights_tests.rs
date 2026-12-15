//! Tests of the listed flights: their spectrum, the list's entry level, a flight listed late.

use super::*;
use physics::atmosphere::ALPHA_DB_PER_KM;
use physics::doc29::atmosphere::place_rates_db_per_m;
use physics::doc29::profiles_generated::NUM_CLASSES;

#[test]
fn a_helicopter_or_no_listed_flight_keeps_the_fallback_spectrum() {
    let rates = place_rates_db_per_m(&ALPHA_DB_PER_KM);
    let flight = |class| LoudFlight {
        icao: 1,
        callsign: String::new(),
        type_designator: String::new(),
        class,
        start_unix: 0,
        period: 0,
        sel_db: 80.0,
        lmax_db: 70.0,
        closest_m: 300.0,
        altitude_m: 400.0,
        track: Vec::new(),
    };
    let fallback = usize::from(FALLBACK_NOISE_CLASS);
    let own = |class| class_spectrum_energy_at(class, 500.0, &rates);
    let helicopter = (0..NUM_CLASSES)
        .find(|&class| own(class).is_none())
        .unwrap();
    assert!(is_helicopter_class(helicopter));
    // A single flight keeps its spectral energy ratios.
    let same_shape = |a: [f64; THIRD_OCTAVES], b: [f64; THIRD_OCTAVES]| {
        (0..THIRD_OCTAVES).all(|n| ((a[n] / b[n]) / (a[0] / b[0]) - 1.0).abs() < 1e-9)
    };
    assert!(same_shape(
        heard_spectrum_energy(&[flight(helicopter)], &rates),
        own(fallback).unwrap()
    ));
    let jet = (0..NUM_CLASSES)
        .find(|&class| own(class).is_some_and(|shape| !same_shape(shape, own(fallback).unwrap())))
        .unwrap();
    assert!(same_shape(
        heard_spectrum_energy(&[flight(jet)], &rates),
        own(jet).unwrap()
    ));
    // Two by their exposure: the jet 10 dB louder in SEL weighs ten times the fallback's.
    let mut loud = flight(jet);
    loud.sel_db += 10.0;
    let mixed = heard_spectrum_energy(&[loud, flight(fallback)], &rates);
    assert!(!same_shape(mixed, own(jet).unwrap()));
    let unlisted = class_spectrum_energy_at(fallback, SPECTRUM_DISTANCE_M, &rates).unwrap();
    assert_eq!(heard_spectrum_energy(&[], &rates), unlisted);
}

/// A stored piece of the fallback class at 300 m, east of the receiver.
fn piece_east(totals: &FlightTotals, key: (u32, u32), east_m: f64) -> PieceRead {
    let piece = FlightPiece {
        flight: 0,
        ends: [[0, 0]; 2],
        altitudes_m: [300.0; 2],
        speed_kt: 160.0,
        class: u16::from(FALLBACK_NOISE_CLASS),
        power_code: 0,
        flags: 1,
        period: 0,
    };
    let geometry = SegmentGeometry {
        start_m: [east_m, -500.0, 300.0],
        end_m: [east_m, 500.0, 300.0],
        ground_under_start_m: 0.0,
        ground_under_end_m: 0.0,
    };
    PieceRead {
        flight: key,
        emission: emission_of(&piece, "", &totals.place),
        geometry,
    }
}

fn read(totals: &mut FlightTotals, (icao, start_unix): (u32, u32), (lmax_db, east_m): (f64, f64)) {
    let piece = piece_east(totals, (icao, start_unix), east_m);
    let new = || LoudFlight {
        icao,
        callsign: String::new(),
        type_designator: String::new(),
        class: usize::from(FALLBACK_NOISE_CLASS),
        start_unix,
        period: 0,
        sel_db: f64::NEG_INFINITY,
        lmax_db: f64::NEG_INFINITY,
        closest_m: east_m,
        altitude_m: 300.0,
        track: Vec::new(),
    };
    let entry = totals.entry_lmax_db();
    totals.read_piece(
        new,
        |floor| (lmax_db >= floor.max(entry)).then_some(lmax_db),
        (east_m, 300.0),
        piece,
    );
}

/// The ten kept as flights are read are the first ten of all of them sorted, and the entry
/// level the tenth's Lmax, however the flights rise, tie or stay without a level.
#[test]
fn the_listed_ten_and_their_entry_level_follow_every_flight_read() {
    let mut totals = FlightTotals::default();
    let mut maxima = HashMap::<(u32, u32), f64>::new();
    let mut state = 1u64;
    for _ in 0..3_000 {
        state =
            (state.wrapping_mul(6_364_136_223_846_793_005)).wrapping_add(1_442_695_040_888_963_407);
        let icao = (state >> 40) as u32 % 30;
        let lmax_db = if (state >> 16).is_multiple_of(50) {
            f64::NEG_INFINITY
        } else {
            ((state >> 20) % 100) as f64 / 2.0
        };
        read(&mut totals, (icao, icao % 3), (lmax_db, 100.0));
        let maximum = maxima.entry((icao, icao % 3)).or_insert(f64::NEG_INFINITY);
        *maximum = maximum.max(lmax_db);
        let mut all: Vec<_> = maxima.iter().collect();
        all.sort_by(|(a, al), (b, bl)| bl.total_cmp(al).then(a.1.cmp(&b.1)).then(a.0.cmp(&b.0)));
        all.truncate(FLIGHTS_SHOWN);
        let loudest = totals.loudest();
        assert_eq!(
            loudest
                .iter()
                .map(|flight| ((flight.icao, flight.start_unix), flight.lmax_db))
                .collect::<Vec<_>>(),
            all.iter()
                .map(|(key, level)| (**key, **level))
                .collect::<Vec<_>>()
        );
        let tenth = all
            .get(FLIGHTS_SHOWN - 1)
            .map_or(f64::NEG_INFINITY, |(_, level)| **level);
        assert_eq!(totals.entry_lmax_db().to_bits(), tenth.to_bits());
    }
}

/// Terrain screening by a fixed loss toward every point.
struct Hill(f64);

impl ReceiverHorizons for Hill {
    fn terrain_loss_db(&self, _point_m: [f64; 3]) -> f64 {
        self.0
    }

    fn building_loss_db(&self, _point_m: [f64; 3]) -> f64 {
        0.0
    }
}

/// A flight listed only in a click's later ring sums every piece it had, in the order read,
/// each screened by the same complete horizon as an eagerly computed piece.
#[test]
fn a_flight_listed_late_sums_every_piece_with_the_complete_horizon() {
    let mut totals = FlightTotals::default();
    // The first ring: eleven flights, flight k at Lmax k, so the
    // quietest, flight 0, is not listed.
    for icao in 0..=FLIGHTS_SHOWN as u32 {
        let level = (f64::from(icao), 100.0 * f64::from(icao + 1));
        read(&mut totals, (icao, 0), level);
    }
    totals.sum_listed(0.0, &Hill(9.0));
    assert_eq!(totals.flights[&(0, 0)].sel_db, f64::NEG_INFINITY);
    assert_eq!(totals.entry_lmax_db(), 1.0);
    // Below the entry, this piece's maximum is pruned, but its exposure must remain.
    read(&mut totals, (0, 0), (0.5, 200.0));
    // The next ring: flight 0 read again, nearer, passes flight 1.
    read(&mut totals, (0, 0), (1.5, 50.0));
    assert_eq!(totals.entry_lmax_db(), 1.5);
    totals.sum_listed(0.0, &Hill(9.0));
    let sel = |east_m: f64| {
        let piece = piece_east(&totals, (0, 0), east_m);
        segment_sel_at_receiver(&piece.emission, &piece.geometry, &Hill(9.0)).sel_db
            + receiver_impedance_for_db(&piece.emission, 0.0)
    };
    let summed = |sels: &[f64]| {
        (sels.iter()).fold(f64::NEG_INFINITY, |sum, &sel| {
            10.0 * (energy(sum) + energy(sel)).log10()
        })
    };
    assert_eq!(
        totals.flights[&(0, 0)].sel_db,
        summed(&[sel(100.0), sel(200.0), sel(50.0)])
    );
    assert_eq!(totals.flights[&(2, 0)].sel_db, summed(&[sel(300.0)]));
    let order: Vec<u32> = totals.loudest().iter().map(|flight| flight.icao).collect();
    assert_eq!(order, [10, 9, 8, 7, 6, 5, 4, 3, 2, 0]);
}
