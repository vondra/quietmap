//! Unit tests for multi-receiver building aircraft box promotion, `heard` counts, pass removal,
//! and unpromoted one-wall sample variance.

use super::*;
use physics::doc29::box_sums::{BoxSums, SegmentEnergies};
use physics::doc29::profiles_generated::profile_idx;
use physics::doc29::screening::Unscreened;
use physics::doc29::segment::{AircraftType, SegmentEmission};
use physics::doc29::thrust::SegmentFlight;
use tiles::aircraft::{BoxPlace, encode};

const TILE: TileId = TileId { x: 2212, y: 1387 };

pub(crate) fn sample_box(east_m: f64) -> AircraftBox {
    let flight = SegmentFlight {
        departure: true,
        on_ground: false,
        speed_kt: 160.0,
        pressure_altitude_m: 600.0,
        climb_sine: 0.08,
        acceleration_ms2: None,
        height_above_field_m: 600.0,
    };
    let emission = SegmentEmission::new(
        &AircraftType::of(profile_idx("A320"), "A320"),
        &flight,
        false,
    )
    .unwrap();
    let mut sums = BoxSums::default();
    sums.add(
        &SegmentEnergies::of(&emission.npd_distance_levels()),
        emission.installation,
        [1.0, 0.0, 0.0],
        [east_m, -150.0, 588.0],
        [east_m, 150.0, 612.0],
    );
    let values = sums.values().unwrap();
    let frame = LocalFrame::at(TILE.centre());
    let centroid = [
        (values.centroid_m[0] * 32_768.0 / frame.east_m_per_unit).round() as i16,
        (-values.centroid_m[1] * 32_768.0 / frame.north_m_per_unit).round() as i16,
    ];
    let cell = centroid.map(|c| ((i32::from(c) + 16_384) / 512) as u16);
    AircraftBox {
        place: BoxPlace {
            zoom: 18,
            cell,
            group: Group::FixedWing,
            ground_m: 0.0,
            clearance_m: 588.0,
            height_m: 98.0,
            centroid,
            first_piece: 0,
            piece_count: 0,
            loudest_lamax_db: f64::NEG_INFINITY,
        },
        centroid_altitude_m: values.centroid_m[2],
        axis_rad: values.axis_rad,
        gradient: values.gradient,
        gradient_spread: values.gradient_spread,
        piece_length_m: values.piece_length_m,
        flights_per_day: [10.0, 0.0, 0.0],
        energy_db: values.levels_db,
        tail_energy_db: values.tail_levels_db,
        lg_scaled_distance: values.scaled_distance_m.map(f64::log10),
        installation_shares: values.installation_shares,
    }
}

/// Promoted boxes must remove their Pass-1 `heard` count and pass-class entry via
/// the same function that added them, and never increment `heard` on out-of-reach walls.
#[test]
fn promoted_box_heard_counts_only_in_reach_walls_and_removes_pass_cleanly() {
    let mut passes = crate::aircraft::FlightPasses::default();
    passes.add_pass(0, 1.0e5, 0.02);
    passes.remove_pass(0, 1.0e5, 0.02);
    assert_eq!(passes, crate::aircraft::FlightPasses::default());

    let bytes = encode(&[sample_box(0.0)], &[], &[]);
    let parsed = Aircraft::parse(&bytes).unwrap();
    let frame = LocalFrame::at(TILE.centre());
    let ring_tile = [RingTile {
        tile: TILE,
        heard: parsed,
    }];
    let receivers = [
        AircraftReceiver {
            position: [-15_990.0, 0.0],
            altitude_m: 4.0,
        },
        AircraftReceiver {
            position: [-16_050.0, 0.0],
            altitude_m: 4.0,
        },
    ];
    let horizons = [Unscreened, Unscreened];
    let mut flights = FlightTotals::default();
    let (totals, variance) = evaluate_ring_aircraft(
        &ring_tile,
        &frame,
        &receivers,
        &[0.5, 0.5],
        &horizons,
        (receivers[0], &Unscreened),
        &mut flights,
        false,
        false,
        123,
    );
    assert_eq!(totals[0].heard, 1, "in-reach wall must count box once");
    assert_eq!(totals[1].heard, 0, "out-of-reach wall must count 0");
    assert_eq!(variance, [0.0; PERIODS], "all boxes promoted -> 0 variance");
    // Exact check: totals[0].energy must match exact all-wall evaluation (Pass-1 scaled sample
    // cleanly removed before Pass-2 exact contribution was added).
    let mut exact_flights = FlightTotals::default();
    let (exact_totals, _) = evaluate_ring_aircraft(
        &ring_tile,
        &frame,
        &receivers,
        &[0.5, 0.5],
        &horizons,
        (receivers[0], &Unscreened),
        &mut exact_flights,
        false,
        true,
        123,
    );
    for p in 0..PERIODS {
        assert!(
            (totals[0].energy[p] - exact_totals[0].energy[p]).abs()
                <= 1e-12 * exact_totals[0].energy[p].max(1.0),
            "period {p}: promoted energy {} != exact {}",
            totals[0].energy[p],
            exact_totals[0].energy[p]
        );
        assert_eq!(
            totals[1].energy[p], 0.0,
            "out-of-reach wall energy must be 0"
        );
    }
}

/// When more than `CERTAIN_BOXES_PER_RING` boxes are present, unpromoted one-wall
/// sampled boxes must report positive sample variance so `lden_upper > lden`.
#[test]
fn unpromoted_boxes_report_positive_sample_variance() {
    let boxes: Vec<AircraftBox> = (0..(CERTAIN_BOXES_PER_RING + 60))
        .map(|i| sample_box((i % 20) as f64 * 50.0))
        .collect();
    let bytes = encode(&boxes, &[], &[]);
    let parsed = Aircraft::parse(&bytes).unwrap();
    let frame = LocalFrame::at(TILE.centre());
    let ring_tile = [RingTile {
        tile: TILE,
        heard: parsed,
    }];
    let receivers = [
        AircraftReceiver {
            position: [-10.0, 0.0],
            altitude_m: 4.0,
        },
        AircraftReceiver {
            position: [10.0, 0.0],
            altitude_m: 4.0,
        },
    ];
    let horizons = [Unscreened, Unscreened];
    let mut flights = FlightTotals::default();
    let (_, variance) = evaluate_ring_aircraft(
        &ring_tile,
        &frame,
        &receivers,
        &[0.5, 0.5],
        &horizons,
        (receivers[0], &Unscreened),
        &mut flights,
        false,
        false,
        999,
    );
    assert!(
        variance[0] > 0.0,
        "unpromoted boxes must produce positive sample variance"
    );
}

/// Counting `ReceiverHorizons` double that verifies Pass 2 reuses Pass 1's stored result at the
/// sampled wall instead of calling `box_at` a second time there.
struct CountingHorizons(std::sync::atomic::AtomicUsize);

impl ReceiverHorizons for CountingHorizons {
    fn terrain_loss_db(&self, _source: [f64; 3]) -> f64 {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        0.0
    }

    fn building_loss_db(&self, _source: [f64; 3]) -> f64 {
        0.0
    }
}

#[test]
fn promoted_box_reuses_pass_one_evaluation_at_sampled_wall() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let bytes = encode(&[sample_box(0.0)], &[], &[]);
    let parsed = Aircraft::parse(&bytes).unwrap();
    let frame = LocalFrame::at(TILE.centre());
    let ring_tile = [RingTile {
        tile: TILE,
        heard: parsed,
    }];
    let receivers = [
        AircraftReceiver {
            position: [-10.0, 0.0],
            altitude_m: 4.0,
        },
        AircraftReceiver {
            position: [10.0, 0.0],
            altitude_m: 4.0,
        },
    ];
    let exact_horizons = [
        CountingHorizons(AtomicUsize::new(0)),
        CountingHorizons(AtomicUsize::new(0)),
    ];
    let mut exact_flights = FlightTotals::default();
    let _ = evaluate_ring_aircraft(
        &ring_tile,
        &frame,
        &receivers,
        &[0.5, 0.5],
        &exact_horizons,
        (receivers[0], &Unscreened),
        &mut exact_flights,
        false,
        true,
        123,
    );
    let calls_per_eval = exact_horizons[0].0.load(Ordering::Relaxed);
    assert!(
        calls_per_eval > 0,
        "box_at must query horizon at least once"
    );

    let fast_horizons = [
        CountingHorizons(AtomicUsize::new(0)),
        CountingHorizons(AtomicUsize::new(0)),
    ];
    let mut fast_flights = FlightTotals::default();
    let _ = evaluate_ring_aircraft(
        &ring_tile,
        &frame,
        &receivers,
        &[0.5, 0.5],
        &fast_horizons,
        (receivers[0], &Unscreened),
        &mut fast_flights,
        false,
        false,
        123,
    );
    let c0 = fast_horizons[0].0.load(Ordering::Relaxed);
    let c1 = fast_horizons[1].0.load(Ordering::Relaxed);
    // Without Pass-1 reuse at `sampled_wall`, one wall would be evaluated twice (`2 * calls_per_eval`).
    assert_eq!(
        (c0, c1),
        (calls_per_eval, calls_per_eval),
        "each wall must be evaluated exactly once across Pass 1 + Pass 2 (got {c0}, {c1}, expected {calls_per_eval})"
    );
}

/// A farther box whose extended flight line passes directly over the building must outrank a
/// nearer box whose flight line passes beside the building.
#[test]
fn flight_line_over_building_outranks_nearer_box_passing_beside_it() {
    let mut overhead = sample_box(0.0);
    // Level east-west flight at 600 m altitude (`axis_rad = 0`, `gradient = 0`):
    // centroid 1,200 m east (3D centroid distance 1,340 m), flight line directly overhead (596 m).
    overhead.axis_rad = 0.0;
    overhead.gradient = 0.0;
    overhead.gradient_spread = 0.0;
    overhead.centroid_altitude_m = 600.0;
    let overhead_xy: [f64; 2] = [1_200.0, 0.0];

    let beside = overhead.clone();
    // Identical level east-west flight 800 m north (3D centroid distance 998 m < 1,340 m,
    // flight line stays 800 m north -> closest slant 998 m > 596 m).
    let beside_xy: [f64; 2] = [0.0, 800.0];

    let midpoint = [0.0, 0.0, 4.0];
    let half_extent = [10.0, 10.0, 2.0];
    let overhead_centroid_dist = overhead_xy[0].hypot(overhead_xy[1]).hypot(596.0);
    let beside_centroid_dist = beside_xy[0].hypot(beside_xy[1]).hypot(596.0);
    assert!(
        beside_centroid_dist < overhead_centroid_dist,
        "beside box centroid ({beside_centroid_dist:.1} m) must be nearer than overhead box ({overhead_centroid_dist:.1} m)"
    );

    let overhead_score = box_ranking_score(&overhead, overhead_xy, midpoint, half_extent, 1.0);
    let beside_score = box_ranking_score(&beside, beside_xy, midpoint, half_extent, 1.0);
    assert!(
        overhead_score > beside_score,
        "box whose line passes over the building ({overhead_score}) must outrank nearer box beside it ({beside_score})"
    );
}

#[test]
fn tile_flight_pieces_many_matches_single_receiver_at_reach_ceiling_and_nan() {
    use crate::aircraft::boxes as bx;
    use physics::bands::energy;
    use physics::doc29::atmosphere::receiver_impedance_db;
    use physics::doc29::boxes::box_pieces_at_receiver;
    let (frame, mut box0) = (LocalFrame::at(TILE.centre()), sample_box(0.0));
    // `(8620 - 4.2) - (1000 - 4.2) = 7619.999999999999 < 7620`: still below ceiling.
    (box0.place.ground_m, box0.centroid_altitude_m) = (1_000.0, 8_620.0);
    box0.gradient_spread = 0.01;
    let bytes = encode(&[box0], &[], &[]);
    let air = Aircraft::parse(&bytes).unwrap();
    let g = TILE.global(air.box_centroid(0));
    let xy = frame.metres_of_steps([g.x as f64, g.y as f64]);
    let rx = |dx, dy| AircraftReceiver {
        position: [xy[0] - dx, xy[1] - dy],
        altitude_m: 4.2,
    };
    let rxs = [rx(16_000.0, 0.000_14), rx(1_200.0, -500.0)];
    let (mut got, rec) = ([Vec::new(), Vec::new()], air.aircraft_box(0));
    let mut push = |i: usize, p, ps| got[i].push((p, ps));
    bx::tile_flight_pieces_many(&air, TILE, &frame, &rxs, 0b11, &|_| 1.0, &mut push);
    assert!(got[0][0].0.asked_m.is_some());
    let tm = [frame.east_m_per_unit, frame.north_m_per_unit];
    let pass = bx::box_passing(&air, &rec, tm).map(|p| 0.5 * p);
    let b3 = |v: [f64; 3]| v.map(f64::to_bits);
    for (i, &r) in rxs.iter().enumerate() {
        assert_eq!(got[i].len(), 2, "receiver {i} pieces");
        let off = bx::centroid_offset_m(air.box_centroid(0), TILE, &frame, r);
        let imp = 0.5 * energy(receiver_impedance_db(r.altitude_m));
        let sc = PERIOD_HOURS.map(|h| imp / (h * 3_600.0));
        let (lo, hi) = box_pieces_at_receiver(&bx::in_receiver_frame(&rec, off, r.altitude_m));
        for ((a, ap), b) in got[i].iter().zip([lo.scaled(sc), hi.unwrap().scaled(sc)]) {
            let l = (b3(a.before_lateral), a.lateral_attenuation_db.to_bits());
            let r = (b3(b.before_lateral), b.lateral_attenuation_db.to_bits());
            assert_eq!(l, r);
            assert_eq!(a.asked_m.map(|m| m.map(b3)), b.asked_m.map(|m| m.map(b3)));
            assert_eq!(b3(*ap), b3(pass));
        }
    }
    // NaN weight and NaN receiver position match a single receiver's pieces; out-of-range mask
    // bits do not panic.
    let mut nan_w = Vec::new();
    bx::tile_flight_pieces_many(
        &air,
        TILE,
        &frame,
        &rxs[1..2],
        0b1,
        &|_| f64::NAN,
        &mut |_, p, ps| {
            nan_w.push((p, ps));
        },
    );
    assert!(
        nan_w.len() == 2
            && nan_w
                .iter()
                .all(|(p, ps)| p.before_lateral[0].is_nan() && ps[0].is_nan())
    );
    let nan_rx = AircraftReceiver {
        position: [f64::NAN, 0.0],
        altitude_m: 4.2,
    };
    let mut nan_p = Vec::new();
    bx::tile_flight_pieces_many(
        &air,
        TILE,
        &frame,
        &[nan_rx],
        0b1,
        &|_| 1.0,
        &mut |_, p, ps| {
            nan_p.push((p, ps));
        },
    );
    let nan_off = bx::centroid_offset_m(air.box_centroid(0), TILE, &frame, nan_rx);
    let nan_imp = 0.5 * energy(receiver_impedance_db(nan_rx.altitude_m));
    let nan_sc = PERIOD_HOURS.map(|h| nan_imp / (h * 3_600.0));
    let (nlo, nhi) =
        box_pieces_at_receiver(&bx::in_receiver_frame(&rec, nan_off, nan_rx.altitude_m));
    let same_f64 = |a: f64, b: f64| (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits();
    assert_eq!(nan_p.len(), 2);
    for ((a, ap), b) in nan_p
        .iter()
        .zip([nlo.scaled(nan_sc), nhi.unwrap().scaled(nan_sc)])
    {
        assert!((0..3).all(|k| same_f64(a.before_lateral[k], b.before_lateral[k])));
        assert!(same_f64(a.lateral_attenuation_db, b.lateral_attenuation_db));
        assert!(a.before_lateral[0] != 0.0 && ap[0] > 0.0);
        assert_eq!(b3(*ap), b3(pass));
        match (a.asked_m, b.asked_m) {
            (Some(am), Some(bm)) => {
                assert!((0..2).all(|r| (0..3).all(|k| same_f64(am[r][k], bm[r][k]))))
            }
            (None, None) => {}
            _ => panic!("asked_m mismatch on NaN receiver"),
        }
    }
    let mut oob = 0usize;
    bx::tile_flight_pieces_many(
        &air,
        TILE,
        &frame,
        &rxs[..1],
        0b10,
        &|_| 1.0,
        &mut |_, _, _| {
            oob += 1;
        },
    );
    assert_eq!(oob, 0);
}
