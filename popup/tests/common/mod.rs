//! Shared synthetic-tile builders for building-level integration tests.

#![allow(dead_code)]

use physics::bands::{BANDS, PERIODS};
use physics::doc29::box_sums::{BoxSums, SegmentEnergies};
use physics::doc29::profiles_generated::profile_idx;
use physics::doc29::segment::{AircraftType, SegmentEmission};
use physics::doc29::thrust::SegmentFlight;
use physics::weather::{COLUMNS, ROWS, SECTORS, WeatherNode, encode as encode_weather};
use popup::answer::{Options, answer};
use popup::json::update_line;
use popup::release::Release;
use popup::surroundings::SurroundingsArchives;
use serde_json::{Value, json};
use std::path::PathBuf;
use tiles::aircraft::{AircraftBox, BoxPlace, Flight, FlightPiece, Group, encode as encode_ac};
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
            address: false,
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
    // The zooms held: a tile's id counts the tiles of the zooms above it, (4^z - 1) / 3 of them.
    let zoom_of = |id: u64| {
        (0..32u8)
            .rfind(|&z| (4u64.pow(u32::from(z)) - 1) / 3 <= id)
            .unwrap()
    };
    header[100] = tiles.iter().map(|(id, _)| zoom_of(*id)).min().unwrap_or(0);
    header[101] = tiles.iter().map(|(id, _)| zoom_of(*id)).max().unwrap_or(0);

    let mut file = Vec::with_capacity(127 + dir.len() + data_blob.len());
    file.extend_from_slice(&header);
    file.extend_from_slice(&dir);
    file.extend_from_slice(&data_blob);
    std::fs::write(path, file).unwrap();
}

/// Builds a synthetic low-altitude fixed-wing flight tile for aircraft integration tests.
pub fn make_low_flight_tile(frame: &LocalFrame, start: [f64; 3], end: [f64; 3]) -> Vec<u8> {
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
