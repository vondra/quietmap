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
