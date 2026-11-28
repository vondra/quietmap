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

fn sample_box(east_m: f64) -> AircraftBox {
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

/// Defect 7: promoted boxes must remove their Pass-1 `heard` count and pass-class entry via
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

/// Defect 7: when more than `CERTAIN_BOXES_PER_RING` boxes are present, unpromoted one-wall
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
