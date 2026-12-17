//! Tests of the sampled façade pairs: the rest's draw cap records what it leaves unproved.

use super::*;
use crate::building::BuildingClick;
use crate::candidates::{AttributeRef, DisplayRef, SourceAttribute};
use crate::obstacles::{Footprint, FootprintRing, Scene};
use crate::place::{BuildingPlace, PlaceReceiver};
use crate::scene::Ground;
use physics::bands::{BANDS, energy};
use physics::bound::receiver_bound;
use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
use tiles::geo::{LocalFrame, TileId};
use tiles::obstacles::EnvelopeClass;
use tiles::sources::Layer;

/// Drives `sample_place_rest` itself on a real multi-receiver building to the quiet draw cap
/// without converging and asserts both that it did not take the normal bound stop and that
/// `layer.omitted_carry` equals the exact unproved cap tail `(remaining - mean).max(0)`.
#[test]
fn sample_place_rest_draw_cap_records_unproved_tail_uncertainty() {
    let tile = TileId { x: 2212, y: 1387 };
    let frame = LocalFrame::at(tile.centre());
    let weather = PlaceWeather {
        favourable: FavourableProbability {
            by_sector: [[0.5; SECTORS]; PERIODS],
        },
        alpha_db_per_km: [0.0; BANDS],
    };
    let mut ground = Ground::new(frame, tile, 1, None);
    ground.insert(tile, None);
    let steps_per_m = 32_768.0 / frame.east_m_per_unit;
    let s = |m: f64| (m * steps_per_m).round() as i16;
    let barrier = tiles::obstacles::Outline {
        footprint_id: 99,
        kind: tiles::obstacles::OutlineKind::Exterior,
        envelope: tiles::obstacles::EnvelopeClass::Residential,
        height_m: 60.0,
        vertices: vec![
            [s(-60.0), s(200.0)],
            [s(-40.0), s(200.0)],
            [s(-40.0), s(-200.0)],
            [s(-60.0), s(-200.0)],
            [s(-60.0), s(200.0)],
        ],
    };
    let obs_bytes = tiles::obstacles::encode(&[barrier]);
    let obs_parsed = tiles::obstacles::Obstacles::parse(&obs_bytes).unwrap();
    let mut obstacles = Scene::new(frame);
    obstacles.insert_all(vec![(tile, Some(obs_parsed))]);
    let place = Place {
        frame,
        centre: tile,
        anchor: tile.centre(),
        anchor_lat: tile.centre().to_degrees().0,
        anchor_lon: tile.centre().to_degrees().1,
        weather,
        receivers: vec![
            PlaceReceiver {
                position: [-5.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: None,
            },
            PlaceReceiver {
                position: [5.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: None,
            },
        ],
        rx_low: [-5.0, 0.0],
        rx_high: [5.0, 0.0],
        building: Some(BuildingPlace {
            click: BuildingClick {
                footprint_id: 77,
                height_m: 10.0,
                receivers: 2,
            },
            footprint: Footprint {
                id: 77,
                height_m: 10.0,
                envelope: EnvelopeClass::Residential,
                rings: vec![FootprintRing {
                    hole: false,
                    points: vec![
                        [-5.0, -5.0],
                        [5.0, -5.0],
                        [5.0, 5.0],
                        [-5.0, 5.0],
                        [-5.0, -5.0],
                    ],
                }],
            },
            exterior_seed: 77,
        }),
    };
    let eval_receivers: Vec<Receiver<'_, '_>> = place
        .receivers
        .iter()
        .map(|r| Receiver {
            ground: &ground,
            obstacles: &obstacles,
            position: r.position,
            altitude_m: r.altitude_m,
            weather,
            reflection_db: 0.0,
            own_footprint: 0,
        })
        .collect();

    // One loud source attribute shared across 1,000 equal-distance candidates at 100 m: 980 are
    // behind the 60 m barrier at x = -100 m (heavily diffracted) and 20 are unobstructed at
    // x = +100 m. All share the same geometric bound so PPS draws have high variance and hit
    // QUIET_MAX_DRAWS without converging against `tol = 0.001`.
    let mut attrs = Attributes::default();
    let band_e = energy(100.0) / BANDS as f64;
    let list = attrs.push(vec![SourceAttribute {
        layer: Layer::Road,
        height_m: 0.5,
        ground_percent: 0,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        home_plant: false,
        group_key: 1,
        energy: [[band_e; BANDS]; PERIODS],
        lden_power: energy(100.0),
    }]);
    let gain = receiver_bound(weather.favourable.maximum(), 0.0, weather.alpha_db_per_km);
    let pieces: Vec<Candidate> = (0..1_000usize)
        .map(|i| {
            let x = if i >= 200 && i % 40 == 0 {
                100.0
            } else {
                -100.0
            };
            let mut c = Candidate {
                layer: Layer::Road,
                line: false,
                order: 0.0,
                display: DisplayRef {
                    ring: 1,
                    tile: 0,
                    attribute: 0,
                },
                group_key: 1,
                attribute: AttributeRef { list, index: 0 },
                ends_m: [[x, 0.0], [x, 0.0]],
                deck_m: None,
                distance_m: 100.0,
                bound: [0.0; PERIODS],
            };
            // Uniform high bound at 100 m keeps every piece in the PPS pool with identical order.
            c.bound = c.bound_at_distance(100.0, &attrs[c.attribute], &gain);
            c.order = lden_energy(&c.bound);
            c
        })
        .collect();
    let gains = [gain, gain];
    let mut queue = LazyPairQueue::new(&pieces, &gains, &place, &attrs, 0.5);
    let mut layer = PlaceLayer::new(Layer::Road, 2);
    let tol = 0.001;
    let omitted_frac = 0.0001;
    sample_place_rest(
        &mut layer,
        0,
        &mut queue,
        &place,
        &eval_receivers,
        &attrs,
        true,
        tol,
        omitted_frac,
        1.0e20,
        77,
    )
    .unwrap();
    assert!(!place.is_outdoor(), "fixture must be a real building");
    let answer = layer.mean_energy(&place);
    let remaining_after = queue.remaining_bound();
    for p in 0..PERIODS {
        assert!(
            layer.mean_estimate[p] > 0.0,
            "period {p}: draw-cap path must record a sampling estimate (not take the normal bound stop)"
        );
        assert!(
            2.0 * layer.mean_variance[p].sqrt() > tol * answer[p],
            "period {p}: fixture must stop at the draw cap without converging"
        );
        let expected_cap_carry = (remaining_after[p] - layer.mean_estimate[p]).max(0.0);
        assert!(
            expected_cap_carry > 10.0 * omitted_frac * answer[p],
            "period {p}: cap carry ({expected_cap_carry}) must exceed normal bound-stop threshold ({})",
            omitted_frac * answer[p]
        );
        assert!(
            (layer.omitted_carry[p] - expected_cap_carry).abs()
                <= 1e-9 * expected_cap_carry.max(1.0),
            "period {p}: omitted_carry ({}) must equal exact cap tail ({expected_cap_carry})",
            layer.omitted_carry[p]
        );
    }
}
