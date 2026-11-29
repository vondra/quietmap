//! Integration tests for building aircraft evaluation: inactive-layer airport ground sources
//! (< -30 dB), 1-exposed-wall anchor flight ranking, and anchor-inclusive terrain/flight coverage.

mod common;

use common::{TILE, make_low_flight_tile, ring_box, road_attr, run_final_json, step, temp_release};
use physics::bands::{BANDS, PERIODS};
use serde_json::json;
use tiles::Kind;
use tiles::geo::{LocalFrame, Mercator, TileId};
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::sources::{Attribute, Layer, Piece, encode};
use tiles::square::write_tiles;

/// Airport ground sources (`Layer::Aircraft` ground candidates) below the `-30 dB` active-layer
/// cutoff (`-35 dB` below road, genuinely exercising the inactive-layer copy branch) must still
/// contribute to building Nden and aircraft share with no airborne boxes or runway rolls.
#[test]
fn inactive_airport_ground_source_contributes_to_nden_and_aircraft_share() {
    let (root, release) = temp_release("airport-ground");
    let building = Outline {
        footprint_id: 0x0033_4455_6677_8899,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 12.0,
        vertices: ring_box(-20.0, -6.0, 20.0, 6.0),
    };
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&[building]))],
    )
    .unwrap();

    let road = Piece {
        ends: [[step(-30.0), step(-30.0)], [step(-30.0), step(30.0)]],
        attribute: 0,
    };
    let taxiway = Piece {
        ends: [[step(30.0), step(-20.0)], [step(30.0), step(20.0)]],
        attribute: 1,
    };
    // 60 dB vs 95 dB road -> -35 dB contrast, strictly below WALL_ACTIVE_RATIO (0.001 = -30 dB).
    let airport_ground_attr = Attribute {
        layer: Layer::Aircraft,
        height_m: 2.0,
        ground_percent: 0,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: 0xeeee_0001,
        emission: [[60.0; BANDS]; PERIODS],
        display: vec![json!("Taxiway A"), json!(""), json!("taxiway")],
    };
    write_tiles(
        &release.year_root,
        Kind::Sources,
        &[(
            TILE,
            encode(
                &[road, taxiway],
                &[
                    road_attr(0xeeee_0002, "Ring Road", 95.0),
                    airport_ground_attr,
                ],
                &[],
            ),
        )],
    )
    .unwrap();

    let (lat, lon) = TILE.centre().to_degrees();
    let ans = run_final_json(&release, lat, lon, Vec::new(), None);
    let aircraft = ans["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source_type"] == "aircraft")
        .expect("aircraft layer");
    let road_lden = ans["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source_type"] == "road")
        .unwrap()["lden"]
        .as_f64()
        .unwrap();
    let ac_lden = aircraft["lden"].as_f64().unwrap();
    assert!(
        road_lden - ac_lden > 30.0,
        "fixture must keep airport ground > 30 dB below road to exercise inactive branch (gap={} dB)",
        road_lden - ac_lden
    );
    assert!(
        aircraft["nden_sone"].as_f64().unwrap_or(0.0) > 0.0,
        "inactive airport ground Nden must be > 0, got {aircraft:?}"
    );
    assert!(
        aircraft["share"].as_f64().unwrap_or(0.0) > 0.0,
        "inactive airport ground share must be > 0, got {aircraft:?}"
    );

    std::fs::remove_dir_all(root).unwrap();
}

/// A building with exactly 1 exposed façade receiver must still behave as a building (not an
/// outdoor click) and rank its loudest flights at the canonical anchor (skipping its own
/// footprint's horizon) rather than at the screened façade receiver.
#[test]
fn one_exposed_wall_building_ranks_flights_at_anchor_not_screened_facade() {
    let (root, release) = temp_release("one-wall-aircraft");
    let outlines = vec![
        Outline {
            footprint_id: 200,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 35.0,
            vertices: ring_box(-10.0, -2.0, 10.0, 2.0),
        },
        Outline {
            footprint_id: 201,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(-20.0, -10.0, -10.0, 10.0),
        },
        Outline {
            footprint_id: 202,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(-10.0, 2.0, 10.0, 10.0),
        },
        Outline {
            footprint_id: 203,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(-10.0, -10.0, 10.0, -2.0),
        },
    ];
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&outlines))],
    )
    .unwrap();

    let frame = LocalFrame::at(TILE.centre());
    let ac_bytes = make_low_flight_tile(&frame, [-120.0, -60.0, 30.0], [-120.0, 60.0, 30.0]);
    write_tiles(&release.year_root, Kind::Aircraft, &[(TILE, ac_bytes)]).unwrap();
    let track_file = tiles::aircraft_tracks::tracks_path(&release.year_root, 0x0011_2233);
    std::fs::create_dir_all(track_file.parent().unwrap()).unwrap();
    std::fs::write(&track_file, b"qmtrk4\n\0\0\0\0\0").unwrap();

    let (lat, lon) = TILE.centre().to_degrees();
    let ans = run_final_json(&release, lat, lon, Vec::new(), None);
    assert_eq!(ans["building"]["facade_receivers"].as_u64(), Some(1));
    let flights = ans["top_flights"].as_array().expect("top_flights");
    assert_eq!(flights.len(), 1);
    let bldg_sel = flights[0]["sel_db"].as_f64().unwrap();
    let bldg_closest = flights[0]["closest_m"].as_f64().unwrap();

    let (east_lat, east_lon) = frame.to_mercator([10.5, 0.0]).to_degrees();
    let screened = run_final_json(&release, east_lat, east_lon, Vec::new(), None);
    let screened_sel = screened["top_flights"][0]["sel_db"].as_f64().unwrap();
    let screened_closest = screened["top_flights"][0]["closest_m"].as_f64().unwrap();
    assert!(
        bldg_sel > screened_sel + 5.0 && bldg_closest < screened_closest - 5.0,
        "1-wall building must rank flights at unscreened anchor (sel={bldg_sel} dB, closest={bldg_closest} m) rather than screened east wall (sel={screened_sel} dB, closest={screened_closest} m)"
    );

    std::fs::remove_dir_all(root).unwrap();
}

fn one_sided_outlines(x0: f64, x1: f64) -> Vec<Outline> {
    vec![
        Outline {
            footprint_id: 400,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 12.0,
            vertices: ring_box(x0, -2.0, x1, 2.0),
        },
        Outline {
            footprint_id: 401,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 12.0,
            vertices: ring_box(x0 - 10.0, -10.0, x0, 10.0),
        },
        Outline {
            footprint_id: 402,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 12.0,
            vertices: ring_box(x0, 2.0, x1, 10.0),
        },
        Outline {
            footprint_id: 403,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 12.0,
            vertices: ring_box(x0, -10.0, x1, -2.0),
        },
    ]
}

/// A one-sided building whose canonical exterior midpoint anchor lies west of its sole exposed
/// east façade must include the anchor `[0, 0]` in `Place::rings_needed` / `tile_gap_m` so the
/// 8 km terrain horizon built at the production anchor loads ring 2 terrain even when the exposed
/// east wall fits inside ring 1.
#[test]
fn anchor_outside_exposed_facade_box_loads_anchor_terrain_ring() {
    let tile_frame = LocalFrame::at(TILE.centre());
    let tile_w = tile_frame.east_m_per_unit;

    // Production exterior midpoint anchor at 7,920 m from ring-1 west edge (< 8,000 m, needs ring
    // 2 terrain); sole exposed east wall at +100 m = 8,020 m (> 8,000 m, fits in ring 1).
    let (root1, release1) = temp_release("anchor-coverage-terrain");
    let anchor_x = (7_920.0 - tile_w) - 0.5 * tile_w;
    let x0 = anchor_x - 100.0;
    let x1 = anchor_x + 100.0;
    write_tiles(
        &release1.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&one_sided_outlines(x0, x1)))],
    )
    .unwrap();
    let ac_bytes = make_low_flight_tile(
        &tile_frame,
        [anchor_x, -60.0, 200.0],
        [anchor_x, 60.0, 200.0],
    );
    write_tiles(&release1.year_root, Kind::Aircraft, &[(TILE, ac_bytes)]).unwrap();
    let track_file1 = tiles::aircraft_tracks::tracks_path(&release1.year_root, 0x0011_2233);
    std::fs::create_dir_all(track_file1.parent().unwrap()).unwrap();
    std::fs::write(&track_file1, b"qmtrk4\n\0\0\0\0\0").unwrap();

    // Assert against the production anchor (exterior midpoint `anchor_x`), NOT the west wall `x0`.
    let anchor_merc = tile_frame.to_mercator([anchor_x, 0.0]);
    let east_merc = tile_frame.to_mercator([x1, 0.0]);
    assert!(
        (anchor_merc.x - (f64::from(TILE.x) - 1.0)) * tile_w < 8_000.0,
        "production anchor must reach past ring 1 west edge"
    );
    assert!(
        (east_merc.x - (f64::from(TILE.x) - 1.0)) * tile_w > 8_000.0,
        "exposed east wall alone must fit inside ring 1 west edge"
    );
    let (lat1, lon1) = anchor_merc.to_degrees();
    let ans1 = run_final_json(&release1, lat1, lon1, Vec::new(), None);
    assert_eq!(ans1["building"]["facade_receivers"].as_u64(), Some(1));
    assert_eq!(ans1["top_flights"].as_array().unwrap().len(), 1);
    std::fs::remove_dir_all(root1).unwrap();
}

/// An aircraft tile reachable only from the production anchor (ring 3 west tile < 16 km from
/// anchor, > 16 km from the sole exposed east wall) must be read and its flight listed.
#[test]
fn anchor_outside_exposed_facade_box_loads_anchor_flight_ring() {
    let tile_frame = LocalFrame::at(TILE.centre());
    let tile_w = tile_frame.east_m_per_unit;
    let (root2, release2) = temp_release("anchor-coverage-flight");
    let anchor2_x = (15_920.0 - 2.0 * tile_w) - 0.5 * tile_w;
    let x2_0 = anchor2_x - 100.0;
    let x2_1 = anchor2_x + 100.0;
    write_tiles(
        &release2.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&one_sided_outlines(x2_0, x2_1)))],
    )
    .unwrap();
    let west_tile = TileId {
        x: TILE.x - 3,
        y: TILE.y,
    };
    let west_frame = LocalFrame::at(west_tile.centre());
    // Place the flight 30 m inside `west_tile`'s east edge (~15,950 m west of anchor2, ~16,050 m
    // west of the exposed east wall).
    let flight_local_x = 0.5 * west_frame.east_m_per_unit - 30.0;
    let west_ac = make_low_flight_tile(
        &west_frame,
        [flight_local_x, -60.0, 200.0],
        [flight_local_x, 60.0, 200.0],
    );
    write_tiles(
        &release2.year_root,
        Kind::AircraftFar,
        &[(west_tile, west_ac)],
    )
    .unwrap();
    let track_file2 = tiles::aircraft_tracks::tracks_path(&release2.year_root, 0x0011_2233);
    std::fs::create_dir_all(track_file2.parent().unwrap()).unwrap();
    std::fs::write(&track_file2, b"qmtrk4\n\0\0\0\0\0").unwrap();

    let anchor2_merc = tile_frame.to_mercator([anchor2_x, 0.0]);
    let east2_merc = tile_frame.to_mercator([x2_1, 0.0]);
    assert!(
        (anchor2_merc.x - (f64::from(TILE.x) - 2.0)) * tile_w < 16_000.0,
        "production anchor must reach ring-3 west aircraft tile"
    );
    assert!(
        (east2_merc.x - (f64::from(TILE.x) - 2.0)) * tile_w > 16_000.0,
        "exposed east wall alone must fall beyond 16 km from ring-3 west tile"
    );
    let (lat2, lon2) = anchor2_merc.to_degrees();
    let ans2 = run_final_json(&release2, lat2, lon2, Vec::new(), None);
    assert_eq!(ans2["building"]["facade_receivers"].as_u64(), Some(1));
    assert_eq!(
        ans2["top_flights"].as_array().unwrap().len(),
        1,
        "flight in tile reachable only from anchor must be listed"
    );
    let _ = Mercator::from_degrees(lat2, lon2);
    std::fs::remove_dir_all(root2).unwrap();
}
