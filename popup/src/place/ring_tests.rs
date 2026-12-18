//! Tests of a ring's aircraft at a building: what it adds to the layer's count of evaluated pairs.

use super::*;
use crate::aircraft::place::tests::sample_box;
use crate::place::rows::tests::two_facade_place;
use tiles::aircraft::{Aircraft, encode};
use tiles::sources::Layer;

/// The aircraft layer's evaluated pairs are its airports' ground pieces at each wall and each
/// ring's flights heard there. A ring adds its flights to the count, here one box at two walls:
/// set anew from what the walls heard, it lost at every ring the ground pieces a wall did not hear.
#[test]
fn a_rings_flights_add_to_the_pairs_the_aircraft_layer_has_counted() {
    let place = two_facade_place();
    let bytes = encode(&[sample_box(0.0)], &[], &[]);
    let ring = [RingTile {
        tile: place.centre,
        heard: Aircraft::parse(&bytes).unwrap(),
    }];
    let receivers = [AircraftReceiver {
        position: [0.0; 2],
        altitude_m: 4.0,
    }; 2];
    let horizons = [Horizons::empty(), Horizons::empty()];
    let mut layer = PlaceLayer::new(Layer::Aircraft, receivers.len());
    let ground_pairs_unheard = 7;
    layer.evaluated_pairs = ground_pairs_unheard;
    AircraftState::new(receivers.len(), &place.weather.alpha_db_per_km).evaluate_ring(
        &ring,
        &[],
        &place,
        &receivers,
        &[0.5, 0.5],
        &horizons,
        (receivers[0], &horizons[0]),
        true,
        1,
        &mut layer,
    );
    assert_eq!(
        layer.evaluated_pairs,
        ground_pairs_unheard + receivers.len()
    );
}
