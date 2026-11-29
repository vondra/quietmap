//! Unit tests for per-wall pilot selection invariants.

use super::*;
use crate::candidates::{AttributeRef, Candidate, DisplayRef, SourceAttribute};
use crate::obstacles::Scene;
use crate::place::PlaceReceiver;
use crate::place::walls::prepare_retained;
use crate::scene::Ground;
use physics::bands::{BANDS, energy, lden_energy};
use physics::weather::{FavourableProbability, PlaceWeather, SECTORS};
use tiles::geo::{LocalFrame, TileId};

/// `keep_progress == true` (picked Round-1 wall) and `keep_progress == false` (unselected wall)
/// must execute the exact same pilot stopping decision and emit identical selections even when
/// the building-wide suffix bound would exceed the wall-specific bound.
#[test]
fn pilot_decision_is_identical_with_or_without_saved_progress() {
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
        receivers: vec![
            PlaceReceiver {
                position: [0.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: None,
            },
            PlaceReceiver {
                position: [40.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 0.5,
                facade: None,
            },
        ],
        rx_low: [0.0, 0.0],
        rx_high: [40.0, 0.0],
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
    let mut attrs = Attributes::default();
    let make_attr = |group_key: u64, power_db: f64| {
        let band_e = energy(power_db) / BANDS as f64;
        SourceAttribute {
            layer: Layer::Road,
            height_m: 0.5,
            ground_percent: 0,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            home_plant: false,
            group_key,
            energy: [[band_e; BANDS]; PERIODS],
            lden_power: energy(power_db),
        }
    };
    let list = attrs.push(vec![
        make_attr(1, 125.0),
        make_attr(2, 74.0),
        make_attr(3, 64.0),
    ]);
    let gain = receiver_bound(weather.favourable.maximum(), 0.0, weather.alpha_db_per_km);
    let mut layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
    // Candidate 0: dominant road near rx 0 (120 dB at 10 m).
    let mut c0 = Candidate {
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
        ends_m: [[-10.0, 0.0], [-10.0, 0.0]],
        deck_m: None,
        distance_m: 10.0,
        bound: [0.0; PERIODS],
    };
    c0.bound = c0.bound_at_distance(10.0, &attrs[c0.attribute], &gain);
    c0.order = lden_energy(&c0.bound);
    layers[Layer::Road as usize].retained.push(c0);
    // Candidates 1..40: moderate roads near rx 0 (74 dB at 10 m) whose wall-0 bound exceeds
    // each suffix item's box bound so `score_top_near_candidates` breaks early at index 40.
    for k in 0..(PILOT_RAYS_PRIMARY - 1) {
        let mut c = Candidate {
            layer: Layer::Road,
            line: false,
            order: 0.0,
            display: DisplayRef {
                ring: 1,
                tile: 0,
                attribute: 1,
            },
            group_key: 2 + k as u64,
            attribute: AttributeRef { list, index: 1 },
            ends_m: [[-10.0, 0.1 * (k + 1) as f64], [-10.0, 0.1 * (k + 1) as f64]],
            deck_m: None,
            distance_m: 10.0,
            bound: [0.0; PERIODS],
        };
        c.bound = c.bound_at_distance(10.0, &attrs[c.attribute], &gain);
        c.order = lden_energy(&c.bound);
        layers[Layer::Road as usize].retained.push(c);
    }
    // Suffix: 3,000 weaker sources near rx 1 (64 dB, box distance 5 m, wall-0 distance 45 m).
    // Each item's box bound sits below `top[39].order` (triggering early break), yet their
    // summed box suffix bound exceeds `OMITTED_ENERGY_FRACTION * c0_energy` while their exact
    // wall-0 bounds stay below it — so an old split pilot would stop at 1 group for
    // `keep_progress == true` and take all 40 groups for `keep_progress == false`.
    for k in 0..3_000usize {
        let mut c = Candidate {
            layer: Layer::Road,
            line: false,
            order: 0.0,
            display: DisplayRef {
                ring: 1,
                tile: 0,
                attribute: 2,
            },
            group_key: 1_000 + k as u64,
            attribute: AttributeRef { list, index: 2 },
            ends_m: [[45.0, (k as f64) * 0.01], [45.0, (k as f64) * 0.01]],
            deck_m: None,
            distance_m: 5.0,
            bound: [0.0; PERIODS],
        };
        c.bound = c.bound_at_distance(5.0, &attrs[c.attribute], &gain);
        c.order = lden_energy(&c.bound);
        layers[Layer::Road as usize].retained.push(c);
    }
    let wall_active = [true, false, false, false, false, false];
    let wall_primary = [true, false, false, false, false, false];
    let flights = [[0.0; PERIODS]; 2];
    let prepared = prepare_retained(
        &mut layers,
        &wall_active,
        &wall_primary,
        &place,
        &flights,
        200.0,
    );
    let road = Layer::Road as usize;
    // Verify directly that `score_top_near_candidates` triggers early break and sits on the
    // opposite side of `OMITTED_ENERGY_FRACTION` from exact wall-0 bounds (`score_near_candidates`).
    let (top_near, suffix_rem) = score_top_near_candidates(
        &prepared[road],
        eval_rx.position,
        &gain,
        &attrs,
        PILOT_RAYS_PRIMARY,
    );
    let (_, exact_rem) = crate::place::walls::score_near_candidates(
        &prepared[road],
        eval_rx.position,
        &gain,
        &attrs,
    );
    assert_eq!(top_near.len(), PILOT_RAYS_PRIMARY);
    let mut scratch = Scratch::default();
    let c0_received = received_bands(
        &eval_rx,
        &prepared[road].near[top_near[0].near_index].1,
        &attrs[prepared[road].near[top_near[0].near_index].1.attribute],
        &mut scratch,
    )
    .unwrap();
    let c0_day = crate::evaluate::period_sums(&c0_received.bands)[0];
    let exact_after_c0 = (exact_rem[0] - top_near[0].bound[0]).max(0.0);
    let suffix_after_c0 = (suffix_rem[0] - top_near[0].bound[0]).max(0.0);
    assert!(
        exact_after_c0 <= OMITTED_ENERGY_FRACTION * c0_day
            && suffix_after_c0 > OMITTED_ENERGY_FRACTION * c0_day,
        "fixture must split the stop rule across exact ({exact_after_c0:.3e}) vs early-break suffix ({suffix_after_c0:.3e}) against threshold {:.3e}",
        OMITTED_ENERGY_FRACTION * c0_day
    );

    let kept = pilot_wall_selections(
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
    let dropped = pilot_wall_selections(
        &layers,
        &prepared,
        &wall_active,
        &wall_primary,
        &place,
        &eval_rx,
        0,
        [0.0; PERIODS],
        &attrs,
        false,
    )
    .unwrap();
    assert_eq!(
        kept.selections[road].contributors.len(),
        PILOT_RAYS_PRIMARY,
        "both modes must follow the early-break suffix bound through all {PILOT_RAYS_PRIMARY} pilot rays"
    );
    assert_eq!(
        kept.selections[road].energy,
        dropped.selections[road].energy
    );
    let mut kept_keys: Vec<u64> = kept.selections[road].contributors.keys().copied().collect();
    let mut dropped_keys: Vec<u64> = dropped.selections[road]
        .contributors
        .keys()
        .copied()
        .collect();
    kept_keys.sort_unstable();
    dropped_keys.sort_unstable();
    assert_eq!(kept_keys, dropped_keys);
}
