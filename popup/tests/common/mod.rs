//! Shared synthetic-tile builders for building-level integration tests.

#![allow(dead_code)]

use physics::bands::{BANDS, PERIODS};
use physics::weather::{COLUMNS, ROWS, SECTORS, WeatherNode, encode as encode_weather};
use popup::answer::{Options, answer};
use popup::json::update_line;
use popup::release::Release;
use popup::surroundings::SurroundingsArchives;
use serde_json::{Value, json};
use std::path::PathBuf;
use tiles::geo::{LocalFrame, TileId};
use tiles::sources::{Attribute, Layer};

pub const TILE: TileId = TileId { x: 2212, y: 1387 };

pub fn temp_release(name: &str) -> (PathBuf, Release) {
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

pub fn steps_per_metre() -> f64 {
    32_768.0 / LocalFrame::at(TILE.centre()).east_m_per_unit
}

pub fn step(metres: f64) -> i16 {
    (metres * steps_per_metre()).round() as i16
}

pub fn ring_box(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[i16; 2]> {
    let (sx0, sx1) = (step(x0), step(x1));
    let (sy0, sy1) = (step(y0), step(y1));
    vec![[sx0, sy1], [sx1, sy1], [sx1, sy0], [sx0, sy0], [sx0, sy1]]
}

pub fn road_attr(group_key: u64, name: &str, level_db: f64) -> Attribute {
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

pub fn run_final_json(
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

/// Writes a minimal valid PMTiles v3 archive (uncompressed root directory, Brotli HM3/HMD payloads).
pub fn write_pmtiles_v3(path: &std::path::Path, mut tiles: Vec<(u64, Vec<u8>)>) {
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
    header[97] = 1;

    let mut file = Vec::with_capacity(127 + dir.len() + data_blob.len());
    file.extend_from_slice(&header);
    file.extend_from_slice(&dir);
    file.extend_from_slice(&data_blob);
    std::fs::write(path, file).unwrap();
}
