//! Integration tests for 200 m outdoor surroundings: zero-exposed-façade buildings, archive error
//! resilience, silence serialization, courtyard vs exterior boundary distance, and CLI tolerance
//! of invalid optional surroundings zoom or missing archives.

mod common;

use common::{TILE, ring_box, road_attr, run_final_json, step, temp_release, write_pmtiles_v3};
use popup::surroundings::SurroundingsArchives;
use std::process::Command;
use tiles::Kind;
use tiles::geo::LocalFrame;
use tiles::hm3::{Metric, TILE_PX, TOTAL_LAYER, encode_metric_tile_fast};
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::sources::{Piece, encode};
use tiles::square::write_tiles;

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

/// A corrupt optional surroundings archive must never discard the final noise answer; when only
/// one metric archive is corrupt, the healthy metric still renders. All-silent outdoor cells
/// (`SILENCE = 254`) must serialize as below-scale `0.0` (not `null`).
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

/// Distinct HM3/HMD values in the building's courtyard, inside a neighbouring building, and
/// outdoors verify both building masking and courtyard boundary distance: bounds tighten around
/// the exact courtyard-boundary value (~2.094 sone / ~54.06 dB) so measuring from the exterior
/// ring alone (~2.084 sone / ~53.78 dB) fails.
#[test]
fn surroundings_masks_neighbours_and_includes_courtyard_from_building_boundary() {
    let (root, release) = temp_release("surr-mask-courtyard");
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
    // Exact courtyard-boundary mean is ~2.094 sone / ~54.06 dB (exterior-only gives ~2.084 / ~53.78).
    assert!(
        (nden - 2.094).abs() <= 0.005,
        "expected courtyard-boundary nden 2.094 ± 0.005 sone, got {nden}"
    );
    assert!(
        (lden - 54.06).abs() <= 0.05,
        "expected courtyard-boundary lden 54.06 ± 0.05 dB, got {lden}"
    );

    std::fs::remove_dir_all(root).unwrap();
}

/// Invalid optional `--surroundings-zoom` (> 255) and missing surroundings archives must never
/// drop the noise answer: `qm-popup` still exits 0 with valid JSON and logs one stderr warning.
#[test]
fn cli_invalid_surroundings_zoom_and_missing_archive_degrade_with_stderr_warning() {
    let (root, release) = temp_release("cli-surr-degrade");
    let road = Piece {
        ends: [[step(-20.0), step(-30.0)], [step(-20.0), step(30.0)]],
        attribute: 0,
    };
    write_tiles(
        &release.year_root,
        Kind::Sources,
        &[(
            TILE,
            encode(&[road], &[road_attr(0xabcd_0001, "Main Road", 90.0)], &[]),
        )],
    )
    .unwrap();

    let (lat, lon) = TILE.centre().to_degrees();
    let bin = env!("CARGO_BIN_EXE_qm-popup");
    let missing = root.join("does-not-exist.pmtiles");

    // 1. Out-of-u8 `--surroundings-zoom 256` degrades gracefully with stderr warning.
    let bad_zoom = Command::new(bin)
        .args([
            "--prepared",
            root.to_str().unwrap(),
            "--year",
            "2026",
            "--lat",
            &lat.to_string(),
            "--lon",
            &lon.to_string(),
            "--surroundings-nden",
            missing.to_str().unwrap(),
            "--surroundings-zoom",
            "256",
        ])
        .output()
        .unwrap();
    assert!(
        bad_zoom.status.success(),
        "invalid optional zoom must not fail click: stderr={}",
        String::from_utf8_lossy(&bad_zoom.stderr)
    );
    let stdout = String::from_utf8(bad_zoom.stdout).unwrap();
    let last: serde_json::Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert!(last["total_lden"].as_f64().unwrap() > 40.0);
    assert!(last["surroundings"].is_null());
    let stderr = String::from_utf8_lossy(&bad_zoom.stderr);
    assert!(
        stderr.contains("surroundings-zoom"),
        "expected stderr warning on invalid zoom, got: {stderr}"
    );

    // 2. Missing configured archive degrades gracefully with one stderr warning.
    let missing_run = Command::new(bin)
        .args([
            "--prepared",
            root.to_str().unwrap(),
            "--year",
            "2026",
            "--lat",
            &lat.to_string(),
            "--lon",
            &lon.to_string(),
            "--surroundings-nden",
            missing.to_str().unwrap(),
            "--surroundings-zoom",
            "13",
        ])
        .output()
        .unwrap();
    assert!(
        missing_run.status.success(),
        "missing optional archive must not fail click: stderr={}",
        String::from_utf8_lossy(&missing_run.stderr)
    );
    let stdout2 = String::from_utf8(missing_run.stdout).unwrap();
    let last2: serde_json::Value = serde_json::from_str(stdout2.lines().last().unwrap()).unwrap();
    assert!(last2["total_lden"].as_f64().unwrap() > 40.0);
    assert!(last2["surroundings"].is_null());
    let stderr2 = String::from_utf8_lossy(&missing_run.stderr);
    assert!(
        stderr2.contains("surroundings archive missing"),
        "expected stderr warning on missing archive, got: {stderr2}"
    );

    std::fs::remove_dir_all(root).unwrap();
}
