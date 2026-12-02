//! Integration tests for a building's most and least exposed façade receivers: on the road's side
//! and on the far side, around the unchanged façade mean, in the final update only, and absent from
//! a building without an exposed façade.

mod common;

use common::{TILE, ring_box, road_attr, step, temp_release};
use popup::answer::{Options, answer};
use popup::json::update_line;
use popup::release::Release;
use serde_json::{Value, json};
use tiles::Kind;
use tiles::geo::{LocalFrame, Mercator};
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::sources::{Piece, encode};
use tiles::square::write_tiles;

/// Every streamed line of a click at `(lat, lon)`.
fn click_lines(release: &Release, lat: f64, lon: f64) -> Vec<Value> {
    let mut lines = Vec::new();
    answer(release, lat, lon, &Options::default(), &mut |update| {
        lines.push(serde_json::from_str::<Value>(&update_line(update, 1)?).unwrap());
        Ok(())
    })
    .unwrap();
    lines
}

fn outline(footprint_id: u64, box_m: [f64; 4]) -> Outline {
    Outline {
        footprint_id,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 12.0,
        vertices: ring_box(box_m[0], box_m[1], box_m[2], box_m[3]),
    }
}

/// A road along the west side of a building, for a census (`<= 8` receivers) and a stratified
/// building: the most exposed receiver stands on the road's side facing it, the least exposed on
/// the far side facing away, the mean between them, and the mean with the click's other levels
/// equal to what the click answered before the two members were added (`before`).
#[test]
fn most_and_least_exposed_face_the_road_and_away_around_the_unchanged_mean() {
    let periods = |day: f64| json!({"day": day, "evening": day, "night": day});
    let census_before = json!({
        "building": {"id": "0022334455667788", "height_m": 12.0, "facade_receivers": 6},
        "total_lden": 86.5,
        "total": {"ld": 80.1, "le": 80.1, "ln": 80.1, "lden": 86.5},
        "loudness": {"mean_sone": periods(47.2), "nden_sone": 63.0},
        "percentiles": {"l5": periods(84.4), "l10": periods(84.4), "l50": periods(80.2),
            "l90": periods(57.6)},
    });
    let stratified_before = json!({
        "building": {"id": "0022334455667788", "height_m": 12.0, "facade_receivers": 22},
        "total_lden": 84.1,
        "total": {"ld": 77.7, "le": 77.7, "ln": 77.7, "lden": 84.1},
        "loudness": {"mean_sone": periods(38.1), "nden_sone": 51.0},
        "percentiles": {"l5": periods(84.4), "l10": periods(84.4), "l50": periods(74.5),
            "l90": periods(50.6)},
    });
    for (label, half_w, half_h, before) in [
        ("census", 5.0, 2.5, census_before),
        ("stratified", 20.0, 6.0, stratified_before),
    ] {
        let (root, release) = temp_release(&format!("exposure-{label}"));
        let building = outline(0x0022_3344_5566_7788, [-half_w, -half_h, half_w, half_h]);
        write_tiles(
            &release.year_root,
            Kind::Obstacles,
            &[(TILE, encode_obstacles(&[building]))],
        )
        .unwrap();
        let road = Piece {
            ends: [
                [step(-half_w - 10.0), step(-30.0)],
                [step(-half_w - 10.0), step(30.0)],
            ],
            attribute: 0,
        };
        let sources = encode(&[road], &[road_attr(0xcccc_0001, "West Street", 92.0)], &[]);
        write_tiles(&release.year_root, Kind::Sources, &[(TILE, sources)]).unwrap();

        let (lat, lon) = TILE.centre().to_degrees();
        let lines = click_lines(&release, lat, lon);
        let (last, partial) = lines.split_last().unwrap();
        for line in partial {
            assert_eq!(line["partial"], json!(true), "{label}");
            assert!(line["building"].get("most_exposed").is_none(), "{label}");
            assert!(line["building"].get("least_exposed").is_none(), "{label}");
        }
        assert_eq!(last["partial"], json!(false), "{label}");

        let building = &last["building"];
        let (most, least) = (&building["most_exposed"], &building["least_exposed"]);
        let lden = |value: &Value| value.as_f64().expect("a level");
        let mean = lden(&last["total_lden"]);
        assert!(
            lden(&most["total_lden"]) > mean + 1.0,
            "{label}: {most} {mean}"
        );
        assert!(
            lden(&least["total_lden"]) < mean - 1.0,
            "{label}: {least} {mean}"
        );
        for exposed in [most, least] {
            assert_eq!(exposed["total_lden"], exposed["total"]["lden"], "{label}");
            for period in ["ld", "le", "ln"] {
                assert!(exposed["total"][period].is_f64(), "{label} {period}");
            }
        }
        let bearing = |exposed: &Value| exposed["bearing_deg"].as_f64().unwrap();
        assert!((bearing(most) - 270.0).abs() < 5.0, "{label}: {most}");
        assert!((bearing(least) - 90.0).abs() < 5.0, "{label}: {least}");
        let receiver_lon = |exposed: &Value| exposed["receiver"][1].as_f64().unwrap();
        assert!(
            receiver_lon(most) < lon && lon < receiver_lon(least),
            "{label}"
        );

        let unchanged = json!({
            "building": {
                "id": building["id"],
                "height_m": building["height_m"],
                "facade_receivers": building["facade_receivers"],
            },
            "total_lden": last["total_lden"],
            "total": last["total"],
            "loudness": last["loudness"],
            "percentiles": last["percentiles"],
        });
        assert_eq!(unchanged, before, "{label}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// A building enclosed by party walls on every side has no exposed receiver, so neither member.
#[test]
fn building_without_exposed_facade_has_no_most_or_least_exposed() {
    let (root, release) = temp_release("exposure-enclosed");
    let outlines = [
        outline(100, [-5.0, -5.0, 5.0, 5.0]),
        outline(101, [-15.0, -15.0, -5.0, 15.0]),
        outline(102, [5.0, -15.0, 15.0, 15.0]),
        outline(103, [-5.0, 5.0, 5.0, 15.0]),
        outline(104, [-5.0, -15.0, 5.0, -5.0]),
    ];
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&outlines))],
    )
    .unwrap();
    let (lat, lon) = TILE.centre().to_degrees();
    let lines = click_lines(&release, lat, lon);
    let building = lines.last().unwrap()["building"]
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(building["facade_receivers"], json!(0));
    assert!(!building.contains_key("most_exposed"));
    assert!(!building.contains_key("least_exposed"));
    std::fs::remove_dir_all(root).unwrap();
}

/// A short loud lane 4 m off the long wall of a 60 m building of 28 receivers, beside a receiver
/// the stratified sample of complete walls leaves out: the most exposed receiver is still the one
/// in front of the lane, as the pilot's loudest wall is completed too (the sample alone gives a
/// level below the mean, 10 dB too low).
#[test]
fn most_exposed_is_found_where_the_stratified_sample_misses_it() {
    let (root, release) = temp_release("exposure-sample-miss");
    let building = outline(0x0033_4455_6677_8899, [-30.0, -3.0, 30.0, 3.0]);
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&[building]))],
    )
    .unwrap();
    let lane_x = 2.5;
    let lane = Piece {
        ends: [
            [step(lane_x - 1.0), step(7.0)],
            [step(lane_x + 1.0), step(7.0)],
        ],
        attribute: 0,
    };
    let sources = encode(&[lane], &[road_attr(0xcccc_0002, "Short Lane", 92.0)], &[]);
    write_tiles(&release.year_root, Kind::Sources, &[(TILE, sources)]).unwrap();

    let (lat, lon) = TILE.centre().to_degrees();
    let lines = click_lines(&release, lat, lon);
    let last = lines.last().unwrap();
    assert_eq!(last["building"]["facade_receivers"], json!(28));
    let most = &last["building"]["most_exposed"];
    let mean = last["total_lden"].as_f64().unwrap();
    assert!(
        most["total_lden"].as_f64().unwrap() > mean + 6.0,
        "{most} {mean}"
    );
    let frame = LocalFrame::at(TILE.centre());
    let [receiver_lat, receiver_lon] = [0, 1].map(|axis| most["receiver"][axis].as_f64().unwrap());
    let receiver_m = frame.to_metres(Mercator::from_degrees(receiver_lat, receiver_lon));
    assert!((receiver_m[0] - lane_x).abs() < 1.0, "{most}");
    std::fs::remove_dir_all(root).unwrap();
}
