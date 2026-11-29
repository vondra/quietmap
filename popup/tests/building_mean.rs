//! Integration tests for exterior-anchored building façade mean, opened-row stability, share-sum
//! determinism across runs, and anchor-inclusive tile coverage.

mod common;

use common::{TILE, make_low_flight_tile, ring_box, road_attr, run_final_json, step, temp_release};
use tiles::Kind;
use tiles::geo::LocalFrame;
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::sources::{Piece, encode};
use tiles::square::write_tiles;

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

/// Opening the sole road of a building (both census `M <= 8` and stratified `M > 8`) must return
/// the exact same headline Lden, Nden, rows and shares as clicking without `--source`, alongside
/// the opened segments and loudest-wall bearing.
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

/// Many contributors plus aircraft on a stratified building must sum to 1.0 in emitted JSON and
/// stay identical across two separate `qm-popup` child processes (distinct OS HashMap random seeds).
#[test]
fn multi_contributor_building_shares_sum_to_one_and_stay_deterministic() {
    let (root, release) = temp_release("share-determinism");
    let building = Outline {
        footprint_id: 0x0044_5566_7788_99aa,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 14.0,
        vertices: ring_box(-25.0, -8.0, 25.0, 8.0),
    };
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&[building]))],
    )
    .unwrap();

    let mut pieces = Vec::new();
    let mut attrs = Vec::new();
    for i in 0..40usize {
        let angle = (i as f64) * std::f64::consts::TAU / 40.0;
        let dist = 18.0 + (i % 7) as f64 * 12.0;
        let cx = dist * angle.cos();
        let cy = dist * angle.sin();
        pieces.push(Piece {
            ends: [
                [step(cx - 8.0), step(cy - 8.0)],
                [step(cx + 8.0), step(cy + 8.0)],
            ],
            attribute: i as u32,
        });
        attrs.push(road_attr(
            0xfeed_0000 + i as u64,
            &format!("Street {i:02}"),
            40.0 + (i % 13) as f64 * 1.1,
        ));
    }
    write_tiles(
        &release.year_root,
        Kind::Sources,
        &[(TILE, encode(&pieces, &attrs, &[]))],
    )
    .unwrap();
    let frame = LocalFrame::at(TILE.centre());
    write_tiles(
        &release.year_root,
        Kind::Aircraft,
        &[(
            TILE,
            make_low_flight_tile(&frame, [-200.0, 0.0, 40.0], [200.0, 0.0, 40.0]),
        )],
    )
    .unwrap();
    let track_file = tiles::aircraft_tracks::tracks_path(&release.year_root, 0x0011_2233);
    std::fs::create_dir_all(track_file.parent().unwrap()).unwrap();
    std::fs::write(&track_file, b"qmtrk4\n\0\0\0\0\0").unwrap();

    let (lat, lon) = TILE.centre().to_degrees();
    let run_child = || -> serde_json::Value {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qm-popup"))
            .args([
                "--prepared",
                root.to_str().unwrap(),
                "--year",
                "2026",
                "--lat",
                &format!("{lat:.8}"),
                "--lon",
                &format!("{lon:.8}"),
            ])
            .output()
            .expect("spawn qm-popup");
        assert!(
            out.status.success(),
            "qm-popup failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        let last = stdout.lines().rfind(|l| !l.trim().is_empty()).unwrap();
        serde_json::from_str(last).unwrap()
    };
    let mut first = run_child();
    let mut second = run_child();

    let rows = first["top_contributors"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        30,
        "more than 30 roads -> top 30 shown + unlisted in rest"
    );
    let row_sum: f64 = rows.iter().map(|r| r["share"].as_f64().unwrap()).sum();
    let aircraft_share: f64 = first["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source_type"] == "aircraft")
        .and_then(|s| s["share"].as_f64())
        .unwrap_or(0.0);
    assert!(
        aircraft_share > 0.001,
        "aircraft flight must contribute measurable share, got {aircraft_share}"
    );
    let rest = first["rest_share"].as_f64().unwrap();
    assert!(
        (row_sum + aircraft_share + rest - 1.0).abs() < 1e-12,
        "emitted row shares ({row_sum}) + aircraft ({aircraft_share}) + rest ({rest}) must equal 1.0"
    );
    for obj in [&mut first, &mut second] {
        obj.as_object_mut().unwrap().remove("stats");
    }
    assert_eq!(
        first, second,
        "two separate qm-popup processes must emit identical JSON"
    );

    std::fs::remove_dir_all(root).unwrap();
}
