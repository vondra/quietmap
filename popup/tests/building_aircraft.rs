//! Integration tests for building aircraft evaluation: inactive-layer airport ground sources
//! (< -30 dB), 1-exposed-wall anchor flight ranking, and anchor-inclusive terrain/flight coverage.

mod common;

use common::{TILE, ring_box, road_attr, run_final_json, step, temp_release};
use physics::bands::{BANDS, PERIODS};
use physics::doc29::box_sums::{BoxSums, SegmentEnergies};
use physics::doc29::profiles_generated::profile_idx;
use physics::doc29::segment::{AircraftType, SegmentEmission};
use physics::doc29::thrust::SegmentFlight;
use serde_json::json;
use tiles::Kind;
use tiles::aircraft::{AircraftBox, BoxPlace, Flight, FlightPiece, Group, encode as encode_ac};
use tiles::geo::{LocalFrame, Mercator};
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::sources::{Attribute, Layer, Piece, encode};
use tiles::square::write_tiles;

fn make_low_flight_tile(frame: &LocalFrame, start: [f64; 3], end: [f64; 3]) -> Vec<u8> {
    let flight = SegmentFlight {
        departure: true,
        on_ground: false,
        speed_kt: 140.0,
        pressure_altitude_m: start[2],
        climb_sine: 0.0,
        acceleration_ms2: None,
        height_above_field_m: start[2],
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
        start,
        end,
    );
    let values = sums.values().unwrap();
    let to_step = |xy: [f64; 2]| {
        [
            (xy[0] * 32_768.0 / frame.east_m_per_unit).round() as i16,
            (-xy[1] * 32_768.0 / frame.north_m_per_unit).round() as i16,
        ]
    };
    let centroid = to_step([values.centroid_m[0], values.centroid_m[1]]);
    let cell = centroid.map(|c| ((i32::from(c) + 16_384) / 512) as u16);
    let ac_box = AircraftBox {
        place: BoxPlace {
            zoom: 18,
            cell,
            group: Group::FixedWing,
            ground_m: 0.0,
            clearance_m: start[2],
            height_m: 10.0,
            centroid,
            first_piece: 0,
            piece_count: 1,
            loudest_lamax_db: 95.0,
        },
        centroid_altitude_m: values.centroid_m[2],
        axis_rad: values.axis_rad,
        gradient: values.gradient,
        gradient_spread: values.gradient_spread,
        piece_length_m: values.piece_length_m,
        flights_per_day: [5.0, 0.0, 0.0],
        energy_db: values.levels_db,
        tail_energy_db: values.tail_levels_db,
        lg_scaled_distance: values.scaled_distance_m.map(f64::log10),
        installation_shares: values.installation_shares,
    };
    let flight_rec = Flight {
        icao: 0x0011_2233,
        callsign: *b"TEST123 ",
        type_designator: *b"A320",
        start_unix: 1_700_000_000,
    };
    let piece = FlightPiece {
        flight: 0,
        ends: [to_step([start[0], start[1]]), to_step([end[0], end[1]])],
        altitudes_m: [start[2], end[2]],
        speed_kt: 140.0,
        class: profile_idx("A320") as u16,
        power_code: emission.power.code(),
        flags: 1,
        period: 0,
    };
    encode_ac(&[ac_box], &[flight_rec], &[piece])
}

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

/// Defect 1 (Review 4): a one-sided building whose canonical exterior anchor lies west of its
/// sole exposed east façade near the west edge of a tile must still include the anchor `[0, 0]`
/// in `Place::rings_needed` / `tile_gap_m` so the 8 km terrain horizon built at the anchor loads
/// ring 2 terrain instead of failing with `terrain of tile ... not read`.
#[test]
fn anchor_outside_exposed_facade_box_loads_anchor_terrain_ring() {
    let (root, release) = temp_release("anchor-coverage");
    let tile_frame = LocalFrame::at(TILE.centre());
    let tile_w = tile_frame.east_m_per_unit;
    // Place the building's west wall (canonical anchor) ~1,750 m from the west edge of TILE so:
    // - distance from anchor to the west edge of ring 1 = tile_w + 1750 m < 8,000 m (needs ring 2!)
    // - building extends 200 m east, party-walled on N, S, W so ONLY the east wall at +200 m is
    //   exposed, whose distance to the west edge of ring 1 = tile_w + 1950 m > 8,000 m (ring 1)!
    // Check tile_w (~6,272 m at TILE y=1387): tile_w + 1650 = 7,922 < 8,000; + 1850 = 8,122 > 8,000.
    let anchor_x_from_west = 7_920.0 - tile_w;
    let x0 = anchor_x_from_west - 0.5 * tile_w;
    let x1 = x0 + 200.0;
    let outlines = vec![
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
    ];
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&outlines))],
    )
    .unwrap();

    // Put a real aircraft box in TILE so lazy building horizon loading runs at the anchor!
    let ac_bytes = make_low_flight_tile(&tile_frame, [x0, -60.0, 200.0], [x0, 60.0, 200.0]);
    write_tiles(&release.year_root, Kind::Aircraft, &[(TILE, ac_bytes)]).unwrap();
    let track_file = tiles::aircraft_tracks::tracks_path(&release.year_root, 0x0011_2233);
    std::fs::create_dir_all(track_file.parent().unwrap()).unwrap();
    std::fs::write(&track_file, b"qmtrk4\n\0\0\0\0\0").unwrap();

    // Click inside the building; also check our geometry really straddles the 8 km ring-1 boundary!
    let anchor_merc = tile_frame.to_mercator([x0, 0.0]);
    let east_merc = tile_frame.to_mercator([x1, 0.0]);
    assert!(
        (anchor_merc.x - (f64::from(TILE.x) - 1.0)) * tile_w < 8_000.0,
        "anchor must reach past ring 1 west edge"
    );
    assert!(
        (east_merc.x - (f64::from(TILE.x) - 1.0)) * tile_w > 8_000.0,
        "exposed east wall alone must fit inside ring 1 west edge"
    );

    let (click_lat, click_lon) = tile_frame.to_mercator([0.5 * (x0 + x1), 0.0]).to_degrees();
    // Without the fix (`rx_low` omitting origin `[0, 0]`), `load_terrain_and_build_horizons` loads
    // only ring 1 terrain and `Horizons::build` at the anchor panics/errors with
    // `terrain of tile ... not read`.
    let ans = run_final_json(&release, click_lat, click_lon, Vec::new(), None);
    assert_eq!(ans["building"]["facade_receivers"].as_u64(), Some(1));
    assert_eq!(ans["top_flights"].as_array().unwrap().len(), 1);
    let _ = Mercator::from_degrees(click_lat, click_lon);

    std::fs::remove_dir_all(root).unwrap();
}
