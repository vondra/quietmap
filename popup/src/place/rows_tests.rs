//! Tests of a building's rows: the bands at the overriding energy, an asked source not there.

use super::*;
use crate::building::{BuildingClick, Facade};
use crate::obstacles::{Footprint, Scene};
use crate::place::{BuildingPlace, PlaceReceiver};
use crate::scene::Ground;
use physics::bands::BANDS;
use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
use tiles::geo::{LocalFrame, TileId};
use tiles::obstacles::EnvelopeClass;

/// A building of two façade receivers of equal weight, 10 m apart.
fn two_facade_place(frame: LocalFrame, tile: TileId, weather: PlaceWeather) -> Place {
    let facade = |index: usize, x: f64| Facade {
        position: [x, 0.0],
        outward_bearing_deg: 0.0,
        index,
        reflection_db: 0.0,
    };
    Place {
        frame,
        centre: tile,
        anchor: tile.centre(),
        anchor_lat: tile.centre().to_degrees().0,
        anchor_lon: tile.centre().to_degrees().1,
        weather,
        receivers: vec![
            PlaceReceiver {
                position: [0.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: Some(facade(0, 0.0)),
            },
            PlaceReceiver {
                position: [10.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: Some(facade(1, 10.0)),
            },
        ],
        rx_low: [0.0, 0.0],
        rx_high: [10.0, 0.0],
        building: Some(BuildingPlace {
            click: BuildingClick {
                footprint_id: 42,
                height_m: 8.0,
                receivers: 2,
            },
            footprint: Footprint {
                id: 42,
                height_m: 8.0,
                envelope: EnvelopeClass::Residential,
                rings: Vec::new(),
            },
            exterior_seed: 1,
        }),
    }
}

/// A building's final answer takes each source's energy from the building's own estimate; the
/// source's bands follow it, so a range's shot is told on a building as it is outdoors: the
/// receivers' mean spectrum at the building's level, a wall's alone where no receiver heard it.
#[test]
fn a_building_answer_keeps_the_bands_at_the_overriding_energy() {
    let tile = TileId { x: 2212, y: 1387 };
    let weather = PlaceWeather {
        favourable: FavourableProbability {
            by_sector: [[0.5; SECTORS]; PERIODS],
        },
        alpha_db_per_km: [0.0; BANDS],
    };
    let place = two_facade_place(LocalFrame::at(tile.centre()), tile, weather);
    let heard = |key: u64, low: f64, high: f64| {
        let mut c = crate::percentiles::tests::contributor(key, Layer::Industry, 40.0, 100.0);
        (c.band_hours[0], c.band_hours[4]) = (low, high);
        c
    };
    let mut layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
    let industry = (layers.iter_mut().find(|l| l.layer == Layer::Industry)).unwrap();
    (industry.receivers[0].contributors).insert(1, heard(1, 2.0, 6.0));
    (industry.receivers[1].contributors).insert(1, heard(1, 6.0, 2.0));
    let pilot = [heard(2, 1.0, 3.0)];
    let energy = HashMap::from([(1, [10.0, 0.0, 0.0]), (2, [1.0, 1.0, 1.0])]);
    let merged = merge_contributors(&layers, &place, None, Some((&energy, &[], &pilot)));
    let bands = |key: u64| {
        let c = merged.iter().find(|c| c.group_key == key).unwrap();
        (c.energy, c.band_hours[0], c.band_hours[4], c.band_hours[1])
    };
    // 10 by day for 12 hours: 120 band-hours, half in each band as the two receivers' mean.
    assert_eq!(bands(1), ([10.0, 0.0, 0.0], 60.0, 60.0, 0.0));
    // 1 in every period, 24 band-hours, in the pilot's 1 to 3.
    assert_eq!(bands(2), ([1.0, 1.0, 1.0], 6.0, 18.0, 0.0));
}

/// Asking for a source id absent from a building returns zero pieces and no façade (never
/// naming façade 0 on a zero-energy tie).
#[test]
fn absent_source_id_on_building_names_no_facade() {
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
    let mut obstacles = Scene::new(frame);
    obstacles.insert_all(vec![(tile, None)]);
    let place = two_facade_place(frame, tile, weather);
    let receivers: Vec<Receiver<'_, '_>> = place
        .receivers
        .iter()
        .map(|r| Receiver {
            ground: &ground,
            obstacles: &obstacles,
            position: r.position,
            altitude_m: r.altitude_m,
            weather,
            reflection_db: r.reflection_db,
            own_footprint: 0,
        })
        .collect();
    let mut layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
    let attrs = Attributes::default();
    let (pieces, arrival) = evaluate_opened_source(
        &mut layers,
        &place,
        &receivers,
        &[],
        &[999_999],
        None,
        &attrs,
    )
    .unwrap();
    let arrival = arrival.expect("building query with source key returns arrival summary");
    assert!(pieces.is_empty());
    assert_eq!(arrival.pieces, 0);
    assert!(
        arrival.facade.is_none(),
        "absent source id must not name façade 0, got {:?}",
        arrival.facade
    );

    // Nonempty candidate list where every piece lies beyond `GROUND_REACH_M`: must also yield
    // `arrival.pieces == 0` and `arrival.facade == None` via the post-evaluation guard.
    let mut far_attrs = Attributes::default();
    let list = far_attrs.push(vec![crate::candidates::SourceAttribute {
        layer: Layer::Road,
        height_m: 0.5,
        ground_percent: 0,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        home_plant: false,
        group_key: 888_888,
        energy: [[1.0; BANDS]; PERIODS],
        lden_power: 1.0,
    }]);
    let far_dist = GROUND_REACH_M + 500.0;
    let far_cand = crate::candidates::Candidate {
        layer: Layer::Road,
        line: false,
        order: 1.0,
        display: DisplayRef {
            ring: 1,
            tile: 0,
            attribute: 0,
        },
        group_key: 888_888,
        attribute: crate::candidates::AttributeRef { list, index: 0 },
        ends_m: [[far_dist, 0.0], [far_dist, 0.0]],
        deck_m: None,
        distance_m: far_dist,
        bound: [1.0; PERIODS],
    };
    let (pieces_far, arrival_far) = evaluate_opened_source(
        &mut layers,
        &place,
        &receivers,
        &[far_cand],
        &[888_888],
        None,
        &far_attrs,
    )
    .unwrap();
    let arrival_far = arrival_far.expect("building query with out-of-reach source returns summary");
    assert!(pieces_far.is_empty());
    assert_eq!(arrival_far.pieces, 0);
    assert!(
        arrival_far.facade.is_none(),
        "out-of-reach source must not name façade 0, got {:?}",
        arrival_far.facade
    );
}
