//! Unit tests for complete-wall source selection and ray-cache equivalence.

use super::*;
use crate::candidates::{AttributeRef, DisplayRef, SourceAttribute};
use crate::obstacles::Scene;
use crate::place::PlaceReceiver;
use crate::place::walls::prepare_retained;
use crate::scene::Ground;
use physics::bands::{BANDS, energy, lden_energy};
use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
use tiles::geo::{LocalFrame, TileId};

/// A daytime-only road group sitting at ranks 513..768 when night has zero remaining bound
/// Must remain in the proven prefix (keeping its contributor record and passes) rather than
/// Being pushed into the sampled steady tail by a night-only cutoff at 512.
#[test]
fn daytime_only_road_between_512_and_768_stays_proven_when_night_is_tight() {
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
    let place = Place {
        frame,
        centre: tile,
        anchor: tile.centre(),
        anchor_lat: tile.centre().to_degrees().0,
        anchor_lon: tile.centre().to_degrees().1,
        weather,
        unmodelled: Vec::new(),
        receivers: vec![PlaceReceiver {
            position: [0.0, 0.0],
            altitude_m: 4.0,
            reflection_db: 0.0,
            weight: 1.0,
            facade: None,
        }],
        rx_low: [0.0, 0.0],
        rx_high: [0.0, 0.0],
        building: None,
    };
    let eval_rx = Receiver {
        ground: &ground,
        obstacles: &obstacles,
        position: [0.0, 0.0],
        altitude_m: 4.0,
        weather,
        reflection_db: 0.0,
        own_footprint: 0,
    };
    let gain = receiver_bound(weather.favourable.maximum(), 0.0, weather.alpha_db_per_km);
    let day_band = energy(90.0) / BANDS as f64;
    let mut attrs = Attributes::default();
    let mut attr_list = Vec::new();
    let mut layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 1)).collect();
    let target_key = 99_999u64;
    // 900 comparable daytime-only (zero night) road pieces at increasing distances from 100 m:
    // ranks 0..512 fill the old 512 cutoff, rank 512..520 holds `target_key`, and 520..900
    // keep day remaining bound above `OMITTED_ENERGY_FRACTION` and force a non-exhaustive tail.
    for k in 0..900usize {
        let group_key = if (512..520).contains(&k) {
            target_key
        } else {
            1 + k as u64
        };
        attr_list.push(SourceAttribute {
            layer: Layer::Road,
            height_m: 0.5,
            ground_percent: 0,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            home_plant: false,
            group_key,
            energy: [[day_band; BANDS], [0.0; BANDS], [0.0; BANDS]],
            lden_power: energy(90.0) * 0.5,
        });
    }
    let list = attrs.push(attr_list);
    for k in 0..900usize {
        let dist = 100.0 + (k as f64) * 0.05;
        let group_key = if (512..520).contains(&k) {
            target_key
        } else {
            1 + k as u64
        };
        let mut c = Candidate {
            layer: Layer::Road,
            line: false,
            order: 0.0,
            display: DisplayRef {
                ring: 1,
                tile: 0,
                attribute: k as u32,
            },
            group_key,
            attribute: AttributeRef {
                list,
                index: k as u32,
            },
            ends_m: [[dist, 0.0], [dist, 0.0]],
            deck_m: None,
            distance_m: dist,
            bound: [0.0; PERIODS],
        };
        c.bound = c.bound_at_distance(dist, &attrs[c.attribute], &gain);
        c.order = lden_energy(&c.bound);
        layers[Layer::Road as usize].retained.push(c);
    }
    let wall_active = [true, false, false, false, false, false];
    let wall_primary = [true, false, false, false, false, false];
    let flights = [[0.0; PERIODS]];
    let prepared = prepare_retained(
        &mut layers,
        &wall_active,
        &wall_primary,
        &place,
        &flights,
        200.0,
    );
    let selections = complete_wall_selections(
        &layers,
        &prepared,
        &wall_active,
        &wall_primary,
        &place,
        &eval_rx,
        0,
        [0.0; PERIODS],
        &attrs,
        42,
        None,
        false,
    )
    .unwrap();
    let road = &selections[Layer::Road as usize];
    assert!(
        road.contributors.contains_key(&target_key),
        "daytime-only road at ranks 513..520 must stay in proven contributors (not dropped to sampled steady rest)"
    );
    assert!(
        road.contributors[&target_key].energy[0] > 0.0,
        "proven daytime-only road must carry positive daytime energy"
    );
}

/// A wall resumed from its pilot state must produce the exact same completed
/// Energy and contributors as a cold completion when the pilot's per-ray check would otherwise
/// Stop after piece 0 while a cold batch of 16 also evaluates piece 1.
#[test]
fn resumed_wall_completion_matches_cold_completion_when_pilot_stops_early() {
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
    let place = Place {
        frame,
        centre: tile,
        anchor: tile.centre(),
        anchor_lat: tile.centre().to_degrees().0,
        anchor_lon: tile.centre().to_degrees().1,
        weather,
        unmodelled: Vec::new(),
        receivers: vec![PlaceReceiver {
            position: [0.0, 0.0],
            altitude_m: 4.0,
            reflection_db: 0.0,
            weight: 1.0,
            facade: None,
        }],
        rx_low: [0.0, 0.0],
        rx_high: [0.0, 0.0],
        building: None,
    };
    let eval_rx = Receiver {
        ground: &ground,
        obstacles: &obstacles,
        position: [0.0, 0.0],
        altitude_m: 4.0,
        weather,
        reflection_db: 0.0,
        own_footprint: 0,
    };
    let gain = receiver_bound(weather.favourable.maximum(), 0.0, weather.alpha_db_per_km);
    // Two road pieces at 50 m: piece 0 (100 dB) vs piece 1 (65 dB), so after piece 0 alone
    // remaining_bound(piece 1) < OMITTED_ENERGY_FRACTION * received(piece 0), yet both sit
    // inside the first cold batch of MINIMUM_BATCH (16).
    let loud_band = energy(100.0) / BANDS as f64;
    let quiet_band = energy(65.0) / BANDS as f64;
    let mut attrs = Attributes::default();
    let list = attrs.push(vec![
        SourceAttribute {
            layer: Layer::Road,
            height_m: 0.5,
            ground_percent: 0,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            home_plant: false,
            group_key: 101,
            energy: [[loud_band; BANDS]; PERIODS],
            lden_power: energy(100.0),
        },
        SourceAttribute {
            layer: Layer::Road,
            height_m: 0.5,
            ground_percent: 0,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            home_plant: false,
            group_key: 202,
            energy: [[quiet_band; BANDS]; PERIODS],
            lden_power: energy(78.0),
        },
    ]);
    let mut layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 1)).collect();
    for (idx, group_key) in [(0u32, 101u64), (1u32, 202u64)] {
        let mut c = Candidate {
            layer: Layer::Road,
            line: false,
            order: 0.0,
            display: DisplayRef {
                ring: 1,
                tile: 0,
                attribute: idx,
            },
            attribute: AttributeRef { list, index: idx },
            group_key,
            ends_m: [[50.0, 0.0], [50.0, 0.0]],
            deck_m: None,
            distance_m: 50.0,
            bound: [0.0; PERIODS],
        };
        c.bound = c.bound_at_distance(50.0, &attrs[c.attribute], &gain);
        c.order = lden_energy(&c.bound);
        layers[Layer::Road as usize].retained.push(c);
    }
    let wall_active = [true, false, false, false, false, false];
    let wall_primary = [true, false, false, false, false, false];
    let flights = [[0.0; PERIODS]];
    let prepared = prepare_retained(
        &mut layers,
        &wall_active,
        &wall_primary,
        &place,
        &flights,
        200.0,
    );
    let pilot = crate::place::wall_pilot::pilot_wall_selections(
        &layers,
        &prepared,
        &wall_active,
        &wall_primary,
        &place,
        &eval_rx,
        0,
        [0.0; PERIODS],
        &attrs,
        true,
    )
    .unwrap();
    let resumed = complete_wall_selections(
        &layers,
        &prepared,
        &wall_active,
        &wall_primary,
        &place,
        &eval_rx,
        0,
        [0.0; PERIODS],
        &attrs,
        42,
        Some(&pilot.rays),
        false,
    )
    .unwrap();
    let cold = complete_wall_selections(
        &layers,
        &prepared,
        &wall_active,
        &wall_primary,
        &place,
        &eval_rx,
        0,
        [0.0; PERIODS],
        &attrs,
        42,
        None,
        false,
    )
    .unwrap();
    let r_road = &resumed[Layer::Road as usize];
    let c_road = &cold[Layer::Road as usize];
    let r_keys: std::collections::BTreeSet<u64> = r_road.contributors.keys().copied().collect();
    let c_keys: std::collections::BTreeSet<u64> = c_road.contributors.keys().copied().collect();
    assert!(
        c_keys.contains(&101) && c_keys.contains(&202),
        "cold completion must hear both pieces 101 and 202 in batch 1, got {c_keys:?} (energy {:?})",
        c_road.energy
    );
    assert_eq!(
        r_keys, c_keys,
        "resumed wall must hear the exact same contributors as cold completion (resumed {r_keys:?} energy {:?}, cold {c_keys:?} energy {:?})",
        r_road.energy, c_road.energy
    );
    assert_eq!(
        r_road.energy, c_road.energy,
        "resumed wall energy must match cold completion"
    );
}
