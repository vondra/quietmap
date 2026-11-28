//! Integration tests for exterior-anchored building façade mean, uneven wall weights, opened-row
//! loudest wall, and zero-exposed-façade boundary surroundings.

use physics::bands::{BANDS, PERIODS};
use physics::weather::{COLUMNS, ROWS, SECTORS, WeatherNode, encode as encode_weather};
use popup::answer::{Options, answer};
use popup::json::update_line;
use popup::release::Release;
use popup::surroundings::SurroundingsArchives;
use serde_json::{Value, json};
use std::path::PathBuf;
use tiles::Kind;
use tiles::geo::{LocalFrame, TileId};
use tiles::hm3::{Metric, TILE_PX, TOTAL_LAYER, encode_metric_tile_fast};
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::sources::{Attribute, Layer, Piece, encode};
use tiles::square::write_tiles;

const TILE: TileId = TileId { x: 2212, y: 1387 };

fn temp_release(name: &str) -> (PathBuf, Release) {
    let root = std::env::temp_dir().join(format!("qm-bldg-mean-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("2026")).unwrap();
    let weather = vec![
        WeatherNode {
            percent: [[50u8; SECTORS]; PERIODS],
            ..WeatherNode::default()
        };
        ROWS * COLUMNS
    ];
    std::fs::write(root.join("2026/weather"), encode_weather(&weather)).unwrap();
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2027-01-01"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    (root, release)
}

fn steps_per_metre() -> f64 {
    32_768.0 / LocalFrame::at(TILE.centre()).east_m_per_unit
}

fn step(metres: f64) -> i16 {
    (metres * steps_per_metre()).round() as i16
}

fn ring_box(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[i16; 2]> {
    let (sx0, sx1) = (step(x0), step(x1));
    let (sy0, sy1) = (step(y0), step(y1));
    vec![[sx0, sy1], [sx1, sy1], [sx1, sy0], [sx0, sy0], [sx0, sy1]]
}

fn road_attr(group_key: u64, name: &str, level_db: f64) -> Attribute {
    Attribute {
        layer: Layer::Road,
        height_m: 0.5,
        ground_percent: 0,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key,
        emission: [[level_db; BANDS]; PERIODS],
        display: vec![json!(name), json!(""), json!("tertiary")],
    }
}

fn run_final_json(
    release: &Release,
    lat: f64,
    lon: f64,
    source: Vec<u64>,
    surroundings: Option<SurroundingsArchives>,
) -> Value {
    let mut last = None;
    answer(
        release,
        lat,
        lon,
        &Options {
            exact: false,
            source,
            piece: None,
            surroundings,
        },
        &mut |update| {
            last = Some(serde_json::from_str::<Value>(&update_line(update, 1)?).unwrap());
            Ok(())
        },
    )
    .unwrap();
    last.expect("final update")
}

/// Two clicks at opposite ends of one building must produce bit-for-bit identical answers
/// (excluding `center` and `stats`), with no `building.facade` field, no averaged
/// `contributor.path`, shares summing to 1, and opened-row `--source` identifying the single
/// loudest wall.
#[test]
fn exterior_invariance_and_opened_row_loudest_wall() {
    let (root, release) = temp_release("invariance");
    let half_w = 20.0;
    let half_h = 6.0;
    let bldg_id = 0x0011_2233_4455_6677u64;
    let building = Outline {
        footprint_id: bldg_id,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 14.0,
        vertices: ring_box(-half_w, -half_h, half_w, half_h),
    };
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&[building]))],
    )
    .unwrap();

    let road_west = Piece {
        ends: [
            [step(-half_w - 10.0), step(-30.0)],
            [step(-half_w - 10.0), step(30.0)],
        ],
        attribute: 0,
    };
    let road_east = Piece {
        ends: [
            [step(half_w + 10.0), step(-30.0)],
            [step(half_w + 10.0), step(30.0)],
        ],
        attribute: 1,
    };
    let sources = encode(
        &[road_west, road_east],
        &[
            road_attr(0xaaaa_0001, "Loud Avenue", 95.0),
            road_attr(0xbbbb_0002, "Quiet Lane", 78.0),
        ],
        &[],
    );
    write_tiles(&release.year_root, Kind::Sources, &[(TILE, sources)]).unwrap();

    let frame = LocalFrame::at(TILE.centre());
    let (lat_a, lon_a) = frame.to_mercator([-half_w + 2.0, -2.0]).to_degrees();
    let (lat_b, lon_b) = frame.to_mercator([half_w - 2.0, 2.0]).to_degrees();

    let mut ans_a = run_final_json(&release, lat_a, lon_a, Vec::new(), None);
    let mut ans_b = run_final_json(&release, lat_b, lon_b, Vec::new(), None);

    let bldg_obj = ans_a["building"].as_object().expect("building object");
    assert_eq!(bldg_obj["id"].as_str(), Some("0011223344556677"));
    assert!(bldg_obj["facade_receivers"].as_u64().unwrap() > 10);
    assert!(!bldg_obj.contains_key("facade"));
    assert!(!bldg_obj.contains_key("perimeter_m"));

    let rows = ans_a["top_contributors"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert!(row.get("path").is_none());
    }
    let share_sum: f64 = rows
        .iter()
        .map(|r| r["share"].as_f64().unwrap())
        .sum::<f64>()
        + ans_a["rest_share"].as_f64().unwrap();
    assert!((share_sum - 1.0).abs() < 1e-6, "share_sum={share_sum}");

    for obj in [&mut ans_a, &mut ans_b] {
        obj.as_object_mut().unwrap().remove("center");
        obj.as_object_mut().unwrap().remove("stats");
    }
    assert_eq!(
        ans_a, ans_b,
        "opposite clicks inside one building must match bit-for-bit"
    );

    let opened = run_final_json(&release, lat_b, lon_b, vec![0xaaaa_0001], None);
    let facade = &opened["arrival"]["facade"];
    let bearing = facade["bearing_deg"]
        .as_f64()
        .expect("arrival.facade.bearing_deg");
    assert!(
        (bearing - 270.0).abs() < 5.0,
        "expected west-facing wall (~270 deg) for Loud Avenue, got {bearing}"
    );
    assert!(!opened["pieces"].as_array().unwrap().is_empty());

    std::fs::remove_dir_all(root).unwrap();
}

/// Writes a minimal valid PMTiles v3 archive (uncompressed root directory, Brotli HM3/HMD payloads).
fn write_pmtiles_v3(path: &std::path::Path, mut tiles: Vec<(u64, Vec<u8>)>) {
    tiles.sort_by_key(|(id, _)| *id);
    let mut dir = Vec::new();
    let write_varint = |buf: &mut Vec<u8>, mut v: u64| loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        buf.push(b);
        if v == 0 {
            break;
        }
    };
    write_varint(&mut dir, tiles.len() as u64);
    let mut last_id = 0u64;
    for &(id, _) in &tiles {
        write_varint(&mut dir, id - last_id);
        last_id = id;
    }
    for _ in &tiles {
        write_varint(&mut dir, 1);
    }
    for (_, data) in &tiles {
        write_varint(&mut dir, data.len() as u64);
    }
    for i in 0..tiles.len() {
        write_varint(&mut dir, if i == 0 { 1 } else { 0 });
    }

    let mut data_blob = Vec::new();
    for (_, data) in &tiles {
        data_blob.extend_from_slice(data);
    }

    let mut header = [0u8; 127];
    header[..7].copy_from_slice(b"PMTiles");
    header[7] = 3;
    let put_u64 = |h: &mut [u8], at: usize, v: u64| h[at..at + 8].copy_from_slice(&v.to_le_bytes());
    put_u64(&mut header, 8, 127);
    put_u64(&mut header, 16, dir.len() as u64);
    put_u64(&mut header, 24, 127 + dir.len() as u64);
    put_u64(&mut header, 32, 0);
    put_u64(&mut header, 40, 127 + dir.len() as u64);
    put_u64(&mut header, 48, 0);
    put_u64(&mut header, 56, 127 + dir.len() as u64);
    put_u64(&mut header, 64, data_blob.len() as u64);
    header[97] = 1; // none (uncompressed internal directory)

    let mut file = Vec::with_capacity(127 + dir.len() + data_blob.len());
    file.extend_from_slice(&header);
    file.extend_from_slice(&dir);
    file.extend_from_slice(&data_blob);
    std::fs::write(path, file).unwrap();
}

/// A building completely surrounded by party-wall neighbours has 0 exposed façade receivers
/// (`total_lden == null`) yet must still report 200 m outdoor surroundings measured from its
/// footprint boundary, with Nden and Lden decoded from real PMTiles v3 HM3/HMD archives.
#[test]
fn zero_exposed_receiver_building_keeps_boundary_surroundings() {
    let (root, release) = temp_release("zero-rx-surr");
    let outlines = vec![
        Outline {
            footprint_id: 100,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(-5.0, -5.0, 5.0, 5.0),
        },
        Outline {
            footprint_id: 101,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(-15.0, -15.0, -5.0, 15.0),
        },
        Outline {
            footprint_id: 102,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(5.0, -15.0, 15.0, 15.0),
        },
        Outline {
            footprint_id: 103,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(-5.0, 5.0, 5.0, 15.0),
        },
        Outline {
            footprint_id: 104,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 10.0,
            vertices: ring_box(-5.0, -15.0, 5.0, -5.0),
        },
    ];
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&outlines))],
    )
    .unwrap();

    // z13 HM3 (Nden = 4.0 sone -> cell 120) and HMD (Lden = 60.0 dB -> cell 120) archives.
    let grid = vec![120u8; TILE_PX * TILE_PX];
    let nden_tile = encode_metric_tile_fast(&grid, TOTAL_LAYER, Metric::Nden).unwrap();
    let lden_tile = encode_metric_tile_fast(&grid, TOTAL_LAYER, Metric::Lden).unwrap();
    let mut nden_entries = Vec::new();
    let mut lden_entries = Vec::new();
    for dy in 0..2u32 {
        for dx in 0..2u32 {
            let id = tiles::pmtiles::zxy_to_tile_id(13, TILE.x * 2 + dx, TILE.y * 2 + dy).unwrap();
            nden_entries.push((id, nden_tile.clone()));
            lden_entries.push((id, lden_tile.clone()));
        }
    }
    let nden_path = root.join("total.b1.pmtiles");
    let lden_path = root.join("lden-total.b1.pmtiles");
    write_pmtiles_v3(&nden_path, nden_entries);
    write_pmtiles_v3(&lden_path, lden_entries);

    let (lat, lon) = TILE.centre().to_degrees();
    let ans = run_final_json(
        &release,
        lat,
        lon,
        Vec::new(),
        Some(SurroundingsArchives {
            zoom: 13,
            nden: nden_path,
            lden: Some(lden_path),
        }),
    );
    assert_eq!(ans["building"]["facade_receivers"].as_u64(), Some(0));
    assert!(ans["total_lden"].is_null());
    assert!(ans["loudness"].is_null());
    let surr = ans["surroundings"]
        .as_object()
        .expect("surroundings present");
    assert_eq!(surr["radius_m"].as_u64(), Some(200));
    assert!((surr["nden_sone"].as_f64().unwrap() - 4.0).abs() < 0.05);
    assert!((surr["lden"].as_f64().unwrap() - 60.0).abs() < 0.2);

    std::fs::remove_dir_all(root).unwrap();
}

/// Defect 1: opening the sole road of a building (both census `M <= 8` and stratified `M > 8`)
/// must return the exact same headline Lden, Nden, rows and shares as clicking without `--source`,
/// alongside the opened segments and loudest-wall bearing.
#[test]
fn opening_sole_road_preserves_building_level_and_row() {
    for (label, half_w, half_h) in [("small-census", 5.0, 2.5), ("large-stratified", 20.0, 6.0)] {
        let (root, release) = temp_release(&format!("open-sole-{label}"));
        let building = Outline {
            footprint_id: 0x0022_3344_5566_7788,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 12.0,
            vertices: ring_box(-half_w, -half_h, half_w, half_h),
        };
        write_tiles(
            &release.year_root,
            Kind::Obstacles,
            &[(TILE, encode_obstacles(&[building]))],
        )
        .unwrap();

        let road_key = 0xcccc_0001u64;
        let sole_road = Piece {
            ends: [
                [step(-half_w - 10.0), step(-30.0)],
                [step(-half_w - 10.0), step(30.0)],
            ],
            attribute: 0,
        };
        let sources = encode(
            &[sole_road],
            &[road_attr(road_key, "Sole Street", 92.0)],
            &[],
        );
        write_tiles(&release.year_root, Kind::Sources, &[(TILE, sources)]).unwrap();

        let (lat, lon) = TILE.centre().to_degrees();
        let plain = run_final_json(&release, lat, lon, Vec::new(), None);
        let opened = run_final_json(&release, lat, lon, vec![road_key], None);

        assert!(plain["loudness"]["nden_sone"].as_f64().unwrap() > 1.0);
        assert_eq!(opened["total_lden"], plain["total_lden"], "{label} Lden");
        assert_eq!(opened["loudness"], plain["loudness"], "{label} Nden");
        assert_eq!(
            opened["rest_share"], plain["rest_share"],
            "{label} rest_share"
        );
        let plain_rows = plain["top_contributors"].as_array().unwrap();
        let opened_rows = opened["top_contributors"].as_array().unwrap();
        assert_eq!(opened_rows.len(), plain_rows.len(), "{label} row count");
        assert_eq!(opened_rows.len(), 1, "{label} sole road must remain listed");
        assert_eq!(opened_rows[0]["id"], plain_rows[0]["id"], "{label} row id");
        assert_eq!(
            opened_rows[0]["share"], plain_rows[0]["share"],
            "{label} row share"
        );
        assert!(!opened["pieces"].as_array().unwrap().is_empty());
        assert!(opened["arrival"]["facade"]["bearing_deg"].is_f64());

        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Defect 2: a corrupt optional surroundings archive must never discard the final noise answer;
/// when only one metric archive is corrupt, the healthy metric still renders. All-silent outdoor
/// cells (`SILENCE = 254`) must serialize as below-scale `0.0` (not `null`).
#[test]
fn surroundings_archive_errors_are_nonfatal_and_silence_is_not_null() {
    let (root, release) = temp_release("surr-resilience");
    let road = Piece {
        ends: [[step(-20.0), step(-30.0)], [step(-20.0), step(30.0)]],
        attribute: 0,
    };
    write_tiles(
        &release.year_root,
        Kind::Sources,
        &[(
            TILE,
            encode(&[road], &[road_attr(0xdddd_0001, "Main Road", 90.0)], &[]),
        )],
    )
    .unwrap();

    // Valid HM3 (4.0 sone) + corrupt HMD archive.
    let valid_grid = vec![120u8; TILE_PX * TILE_PX];
    let nden_tile = encode_metric_tile_fast(&valid_grid, TOTAL_LAYER, Metric::Nden).unwrap();
    let mut entries = Vec::new();
    for dy in 0..2u32 {
        for dx in 0..2u32 {
            let id = tiles::pmtiles::zxy_to_tile_id(13, TILE.x * 2 + dx, TILE.y * 2 + dy).unwrap();
            entries.push((id, nden_tile.clone()));
        }
    }
    let valid_nden = root.join("valid-nden.pmtiles");
    let corrupt_lden = root.join("corrupt-lden.pmtiles");
    let corrupt_nden = root.join("corrupt-nden.pmtiles");
    write_pmtiles_v3(&valid_nden, entries);
    std::fs::write(&corrupt_lden, b"not-a-pmtiles-file").unwrap();
    std::fs::write(&corrupt_nden, b"corrupt").unwrap();

    let (lat, lon) = TILE.centre().to_degrees();
    // Corrupt HMD beside valid HM3: noise answer emitted AND valid Nden surroundings preserved.
    let partial_fail = run_final_json(
        &release,
        lat,
        lon,
        Vec::new(),
        Some(SurroundingsArchives {
            zoom: 13,
            nden: valid_nden,
            lden: Some(corrupt_lden),
        }),
    );
    assert!(partial_fail["total_lden"].as_f64().unwrap() > 40.0);
    let surr = partial_fail["surroundings"]
        .as_object()
        .expect("healthy Nden surroundings kept");
    assert!((surr["nden_sone"].as_f64().unwrap() - 4.0).abs() < 0.05);
    assert!(surr["lden"].is_null());

    // Corrupt HM3 alone: noise answer still emitted, surroundings omitted.
    let all_fail = run_final_json(
        &release,
        lat,
        lon,
        Vec::new(),
        Some(SurroundingsArchives {
            zoom: 13,
            nden: corrupt_nden,
            lden: None,
        }),
    );
    assert!(all_fail["total_lden"].as_f64().unwrap() > 40.0);
    assert!(all_fail.get("surroundings").is_none() || all_fail["surroundings"].is_null());

    // All outdoor cells assessed silent (`SILENCE = 254`): both quantities are 0.0, not null.
    let silent_grid = vec![tiles::hm3::SILENCE; TILE_PX * TILE_PX];
    let silent_nden_tile =
        encode_metric_tile_fast(&silent_grid, TOTAL_LAYER, Metric::Nden).unwrap();
    let silent_lden_tile =
        encode_metric_tile_fast(&silent_grid, TOTAL_LAYER, Metric::Lden).unwrap();
    let (mut silent_nden_entries, mut silent_lden_entries) = (Vec::new(), Vec::new());
    for dy in 0..2u32 {
        for dx in 0..2u32 {
            let id = tiles::pmtiles::zxy_to_tile_id(13, TILE.x * 2 + dx, TILE.y * 2 + dy).unwrap();
            silent_nden_entries.push((id, silent_nden_tile.clone()));
            silent_lden_entries.push((id, silent_lden_tile.clone()));
        }
    }
    let silent_nden_path = root.join("silent-nden.pmtiles");
    let silent_lden_path = root.join("silent-lden.pmtiles");
    write_pmtiles_v3(&silent_nden_path, silent_nden_entries);
    write_pmtiles_v3(&silent_lden_path, silent_lden_entries);

    let silent_ans = run_final_json(
        &release,
        lat,
        lon,
        Vec::new(),
        Some(SurroundingsArchives {
            zoom: 13,
            nden: silent_nden_path,
            lden: Some(silent_lden_path),
        }),
    );
    let silent_surr = silent_ans["surroundings"]
        .as_object()
        .expect("all-silent surroundings present");
    assert_eq!(silent_surr["nden_sone"].as_f64(), Some(0.0));
    assert_eq!(
        silent_surr["lden"].as_f64(),
        Some(0.0),
        "all-silent Lden must be 0.0 (below scale), not null"
    );

    std::fs::remove_dir_all(root).unwrap();
}

/// Defect 4: airport ground sources (`Layer::Aircraft` ground candidates) must contribute to
/// building Nden and aircraft share even when below the active-layer ratio (`-20 dB` below road)
/// and with no airborne boxes or runway rolls.
#[test]
fn quiet_airport_ground_source_contributes_to_nden_and_aircraft_share() {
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
    let airport_ground_attr = Attribute {
        layer: Layer::Aircraft,
        height_m: 2.0,
        ground_percent: 0,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: 0xeeee_0001,
        emission: [[75.0; BANDS]; PERIODS],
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
    assert!(
        aircraft["lden"].as_f64().unwrap() > 20.0,
        "airport ground Lden present"
    );
    assert!(
        aircraft["nden_sone"].as_f64().unwrap_or(0.0) > 0.0,
        "airport ground Nden must be > 0, got {aircraft:?}"
    );
    assert!(
        aircraft["share"].as_f64().unwrap_or(0.0) > 0.0,
        "airport ground share must be > 0, got {aircraft:?}"
    );

    std::fs::remove_dir_all(root).unwrap();
}

/// Defect 9: a building with exactly 1 exposed façade receiver must still behave as a building
/// (not an outdoor click) and rank its loudest flights at the canonical anchor (skipping its own
/// footprint's horizon) rather than at the screened façade receiver.
#[test]
fn one_exposed_wall_building_ranks_flights_at_anchor_not_screened_facade() {
    use physics::doc29::box_sums::{BoxSums, SegmentEnergies};
    use physics::doc29::profiles_generated::profile_idx;
    use physics::doc29::segment::{AircraftType, SegmentEmission};
    use physics::doc29::thrust::SegmentFlight;
    use tiles::aircraft::{AircraftBox, BoxPlace, Flight, FlightPiece, Group, encode as encode_ac};

    let (root, release) = temp_release("one-wall-aircraft");
    // Target building: [-10, 10] x [-2, 2], 35 m tall; party walls on N, S, W leave ONLY the
    // 4 m east wall exposed -> exactly 1 façade receiver facing east at (+10.1, 0).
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

    // Low flight 120 m to the WEST at 30 m altitude: blocked by our 35 m building from the east
    // façade (+10.1, 0), but unscreened from our building's own footprint at the anchor!
    let flight = SegmentFlight {
        departure: true,
        on_ground: false,
        speed_kt: 140.0,
        pressure_altitude_m: 30.0,
        climb_sine: 0.0,
        acceleration_ms2: None,
        height_above_field_m: 30.0,
    };
    let emission = SegmentEmission::new(
        &AircraftType::of(profile_idx("A320"), "A320"),
        &flight,
        false,
    )
    .unwrap();
    let start = [-120.0, -60.0, 30.0];
    let end = [-120.0, 60.0, 30.0];
    let mut sums = BoxSums::default();
    sums.add(
        &SegmentEnergies::of(&emission.npd_distance_levels()),
        emission.installation,
        [1.0, 0.0, 0.0],
        start,
        end,
    );
    let values = sums.values().unwrap();
    let frame = LocalFrame::at(TILE.centre());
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
            clearance_m: 30.0,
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
    write_tiles(
        &release.year_root,
        Kind::Aircraft,
        &[(TILE, encode_ac(&[ac_box], &[flight_rec], &[piece]))],
    )
    .unwrap();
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

    // Compare against an outdoor click just outside the east façade (+10.5, 0) where the 35 m
    // building screens the western flight's SEL: anchor ranking must be ~15 dB louder and ~10 m
    // closer than at the screened east wall!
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

/// Strengthened surroundings fixture: distinct HM3/HMD values in the building's courtyard,
/// inside a neighbouring building, and outdoors around the exterior verify both building masking
/// and exterior/courtyard boundary distance.
#[test]
fn surroundings_masks_neighbours_and_includes_courtyard_from_building_boundary() {
    let (root, release) = temp_release("surr-mask-courtyard");
    // Hollow courtyard building [-30, 30] x [-30, 30] with courtyard [-12, 12] x [-12, 12],
    // plus a large loud neighbour [45, 130] x [-60, 60] that must be masked out.
    let outlines = vec![
        Outline {
            footprint_id: 300,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 14.0,
            vertices: ring_box(-30.0, -30.0, 30.0, 30.0),
        },
        Outline {
            footprint_id: 300,
            kind: OutlineKind::Hole,
            envelope: EnvelopeClass::Residential,
            height_m: 14.0,
            vertices: ring_box(-12.0, -12.0, 12.0, 12.0),
        },
        Outline {
            footprint_id: 301,
            kind: OutlineKind::Exterior,
            envelope: EnvelopeClass::Residential,
            height_m: 14.0,
            vertices: ring_box(45.0, -60.0, 130.0, 60.0),
        },
    ];
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&outlines))],
    )
    .unwrap();

    // Paint spatially varying z13 tiles:
    // - courtyard [-12, 12]^2 -> byte 140 (8.0 sone, 70.0 dB) — pulls ring 0 sharply UP
    // - neighbour [45, 130] x [-60, 60] -> byte 200 (64.0 sone, 100.0 dB) — MUST be masked out!
    // - outdoor elsewhere -> byte 100 (2.0 sone, 50.0 dB)
    let frame = LocalFrame::at(TILE.centre());
    let z12_to_px = 2.0 * TILE_PX as f64;
    let mut nden_entries = Vec::new();
    let mut lden_entries = Vec::new();
    for dy in 0..2u32 {
        for dx in 0..2u32 {
            let tx = TILE.x * 2 + dx;
            let ty = TILE.y * 2 + dy;
            let mut grid = vec![100u8; TILE_PX * TILE_PX];
            for ly in 0..TILE_PX {
                let py = ty as f64 * TILE_PX as f64 + ly as f64 + 0.5;
                let merc_y = py / z12_to_px;
                for lx in 0..TILE_PX {
                    let px = tx as f64 * TILE_PX as f64 + lx as f64 + 0.5;
                    let merc_x = px / z12_to_px;
                    let pos = frame.to_metres(tiles::geo::Mercator {
                        x: merc_x,
                        y: merc_y,
                    });
                    if pos[0].abs() <= 12.0 && pos[1].abs() <= 12.0 {
                        grid[ly * TILE_PX + lx] = 140;
                    } else if (45.0..=130.0).contains(&pos[0]) && (-60.0..=60.0).contains(&pos[1]) {
                        grid[ly * TILE_PX + lx] = 200;
                    }
                }
            }
            let id = tiles::pmtiles::zxy_to_tile_id(13, tx, ty).unwrap();
            nden_entries.push((
                id,
                encode_metric_tile_fast(&grid, TOTAL_LAYER, Metric::Nden).unwrap(),
            ));
            lden_entries.push((
                id,
                encode_metric_tile_fast(&grid, TOTAL_LAYER, Metric::Lden).unwrap(),
            ));
        }
    }
    let nden_path = root.join("spatial-nden.pmtiles");
    let lden_path = root.join("spatial-lden.pmtiles");
    write_pmtiles_v3(&nden_path, nden_entries);
    write_pmtiles_v3(&lden_path, lden_entries);

    // Click inside west wing (-20, 0) and east wing (+20, 0): both must return identical
    // surroundings strictly above 2.0 sone / 50 dB (courtyard included in ring 0) and far below
    // what leaking the 64-sone / 100-dB neighbour would give (> 8 sone / > 85 dB).
    let (lat_w, lon_w) = frame.to_mercator([-20.0, 0.0]).to_degrees();
    let (lat_e, lon_e) = frame.to_mercator([20.0, 0.0]).to_degrees();
    let archives = SurroundingsArchives {
        zoom: 13,
        nden: nden_path,
        lden: Some(lden_path),
    };
    let ans_w = run_final_json(&release, lat_w, lon_w, Vec::new(), Some(archives.clone()));
    let ans_e = run_final_json(&release, lat_e, lon_e, Vec::new(), Some(archives));
    assert_eq!(ans_w["surroundings"], ans_e["surroundings"]);
    let nden = ans_w["surroundings"]["nden_sone"].as_f64().unwrap();
    let lden = ans_w["surroundings"]["lden"].as_f64().unwrap();
    assert!(
        nden > 2.05 && nden < 2.5,
        "expected courtyard (8 sone) to lift outdoor mean (2 sone) without leaking 64-sone neighbour, got {nden}"
    );
    assert!(
        lden > 52.0 && lden < 58.0,
        "expected courtyard (70 dB) to lift outdoor mean (50 dB) without leaking 100-dB neighbour, got {lden}"
    );

    std::fs::remove_dir_all(root).unwrap();
}
