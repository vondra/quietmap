//! Tests of the façade walls' stop rule: the secondary stop and the aircraft ground's sample.

use super::*;
use crate::place::PlaceReceiver;
use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
use tiles::geo::{LocalFrame, TileId};

#[test]
fn secondary_stop_checks_omitted_fraction_or_wall_floor_per_period() {
    // Day and evening satisfy omitted_fraction (2 <= 0.04 * 100); night fails omitted_fraction
    // (2 > 0.04 * 1) yet satisfies the -24 dB wall floor (2 <= 0.004 * (1 + 999) = 4).
    let remaining = [2.0, 2.0, 2.0];
    let answer = [100.0, 100.0, 1.0];
    let other = [0.0, 0.0, 999.0];
    assert!(
        layer_bound_satisfied(&remaining, &answer, &other, 0.04, false),
        "secondary layer must stop when each period passes either test"
    );
    assert!(
        !layer_bound_satisfied(&remaining, &answer, &other, 0.04, true),
        "primary layer uses omitted_fraction only and must not stop on night"
    );
}

#[test]
fn inactive_aircraft_ground_sample_ignores_overhead_flight_energy() {
    // Drive `prepare_retained` and `copy_inactive_layer` together: equal walls, ground [2, 6],
    // flights [200, 0], sampled ground mean 10 -> additions must be [5, 15] on both estimate
    // and spectrum (without subtracting flights, wall 0 would pull ~19.4 and wall 1 ~0.6).
    let tile = TileId { x: 2212, y: 1387 };
    let place = Place {
        frame: LocalFrame::at(tile.centre()),
        centre: tile,
        anchor: tile.centre(),
        anchor_lat: tile.centre().to_degrees().0,
        anchor_lon: tile.centre().to_degrees().1,
        weather: PlaceWeather {
            favourable: FavourableProbability {
                by_sector: [[0.5; SECTORS]; PERIODS],
            },
            alpha_db_per_km: [0.0; BANDS],
        },
        receivers: vec![
            PlaceReceiver {
                position: [0.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: None,
            },
            PlaceReceiver {
                position: [10.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: None,
            },
        ],
        rx_low: [0.0, 0.0],
        rx_high: [10.0, 0.0],
        building: None,
    };
    let mut layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
    let flights = [[200.0; PERIODS], [0.0; PERIODS]];
    let ac = &mut layers[Layer::Aircraft as usize];
    ac.receivers[0].energy = [202.0; PERIODS];
    ac.receivers[1].energy = [6.0; PERIODS];
    ac.mean_estimate = [10.0; PERIODS];
    ac.mean_spectrum = [[10.0; BANDS]; PERIODS];

    let prepared = prepare_retained(
        &mut layers,
        &[false; 6],
        &[false; 6],
        &place,
        &flights,
        100.0,
    );
    let ac_prep = &prepared[Layer::Aircraft as usize];
    assert_eq!(ac_prep.mean_direct, [4.0; PERIODS]);

    let mut w0 = LayerSelection::new(Layer::Aircraft);
    let mut w1 = LayerSelection::new(Layer::Aircraft);
    copy_inactive_layer(
        &layers[Layer::Aircraft as usize],
        &ac_prep.mean_direct,
        0,
        flights[0],
        &mut w0,
    );
    copy_inactive_layer(
        &layers[Layer::Aircraft as usize],
        &ac_prep.mean_direct,
        1,
        flights[1],
        &mut w1,
    );
    for p in 0..PERIODS {
        assert!(
            (w0.estimate[p] - 5.0).abs() < 1e-12,
            "w0.estimate={:?}",
            w0.estimate
        );
        assert!(
            (w1.estimate[p] - 15.0).abs() < 1e-12,
            "w1.estimate={:?}",
            w1.estimate
        );
        for b in 0..BANDS {
            assert!((w0.spectrum[p][b] - 5.0).abs() < 1e-12);
            assert!((w1.spectrum[p][b] - 15.0).abs() < 1e-12);
        }
    }
}
