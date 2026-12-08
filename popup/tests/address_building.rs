//! A house-number search result opens the building beside it: on its outline or within a metre of
//! it, the nearest building, and only as an address; a click at the same point stays outdoors, and
//! so does an address 1.5 m off the wall. The answer carries the outline of the building it is for.

mod common;

use common::{TILE, ring_box, step, temp_release};
use popup::answer::{Options, answer};
use popup::json::update_line;
use popup::release::Release;
use serde_json::{Value, json};
use tiles::Kind;
use tiles::geo::LocalFrame;
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::square::write_tiles;

const HOUSE: u64 = 0x0044_5566_7788_0001;
const TOWER: u64 = 0x0044_5566_7788_0002;

fn building(footprint_id: u64, height_m: f64, vertices: Vec<[i16; 2]>) -> Outline {
    Outline {
        footprint_id,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m,
        vertices,
    }
}

/// The final update at `at` (metres east and north of the tile's centre), asked as a house-number
/// result or as a click.
fn final_answer(release: &Release, at: [f64; 2], address: bool) -> Value {
    let (lat, lon) = LocalFrame::at(TILE.centre()).to_mercator(at).to_degrees();
    let options = Options {
        address,
        ..Options::default()
    };
    let mut last = None;
    answer(release, lat, lon, &options, &mut |update| {
        last = Some(serde_json::from_str::<Value>(&update_line(update, 1)?).unwrap());
        Ok(())
    })
    .unwrap();
    last.expect("a final update")
}

fn building_id(answer: &Value) -> Value {
    answer["building"].get("id").cloned().unwrap_or(Value::Null)
}

#[test]
fn an_address_on_or_within_a_metre_of_an_outline_opens_the_nearest_building() {
    let (root, release) = temp_release("address-building");
    // A 9 m house 20 x 10 m, and 1 m north of it a 20 m tower: an address between them is nearer
    // the house. Tile-local y runs south, so the house's north wall is at step(-5).
    let house = ring_box(-10.0, -5.0, 10.0, 5.0);
    let tower = ring_box(-10.0, -15.0, 10.0, -6.0);
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(
            TILE,
            encode_obstacles(&[
                building(HOUSE, 9.0, house.clone()),
                building(TOWER, 20.0, tower),
            ]),
        )],
    )
    .unwrap();
    let frame = LocalFrame::at(TILE.centre());
    let metres = |vertex: [i16; 2]| frame.to_metres(TILE.to_mercator(vertex));
    // The north-east corner, a point the crossing parity counts outdoors.
    let corner = metres([step(10.0), step(-5.0)]);
    let [east_wall, _] = metres([step(10.0), 0]);
    let near_wall = [east_wall + 0.8, 0.0];
    let off_wall = [east_wall + 1.5, 0.0];
    let between = [0.0, metres([0, step(-5.0)])[1] + 0.3];

    let house_id = json!(format!("{HOUSE:016x}"));
    for (name, at) in [
        ("corner", corner),
        ("0.8 m off the wall", near_wall),
        ("0.3 m from the house, 0.7 m from the taller tower", between),
    ] {
        assert_eq!(
            building_id(&final_answer(&release, at, true)),
            house_id,
            "{name}"
        );
        assert_eq!(
            final_answer(&release, at, false)["building"],
            Value::Null,
            "{name}"
        );
    }
    assert_eq!(
        final_answer(&release, off_wall, true)["building"],
        Value::Null
    );

    // The outline is the house's ring as stored: [lat, lon] at every vertex to 1e-6 degrees, closed.
    let outline = &final_answer(&release, corner, true)["building"]["outline"];
    let rings = outline.as_array().expect("an outline");
    assert_eq!(rings.len(), 1, "{outline}");
    let ring = rings[0].as_array().unwrap();
    assert_eq!(ring.len(), house.len(), "{outline}");
    for (point, &vertex) in ring.iter().zip(&house) {
        let (lat, lon) = TILE.to_mercator(vertex).to_degrees();
        let [got_lat, got_lon] = [0, 1].map(|axis| point[axis].as_f64().unwrap());
        assert!(
            (got_lat - lat).abs() < 6e-7 && (got_lon - lon).abs() < 6e-7,
            "{point} against {lat}, {lon}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_courtyard_none_of_its_records_exteriors_holds_opens_no_far_building() {
    let (root, release) = temp_release("address-courtyard");
    // A record's courtyard ring 0.3 m east of an address, its only exterior 20 m away, so that no
    // exterior of the record holds the courtyard; the house's wall 0.8 m west of the address.
    const FAR: u64 = 0x0044_5566_7788_0003;
    let courtyard = Outline {
        footprint_id: FAR,
        kind: OutlineKind::Hole,
        envelope: EnvelopeClass::Residential,
        height_m: 30.0,
        vertices: ring_box(11.1, -2.0, 13.0, 2.0),
    };
    write_tiles(
        &release.year_root,
        Kind::Obstacles,
        &[(
            TILE,
            encode_obstacles(&[
                building(HOUSE, 9.0, ring_box(-10.0, -5.0, 10.0, 5.0)),
                building(FAR, 30.0, ring_box(30.0, -5.0, 50.0, 5.0)),
                courtyard,
            ]),
        )],
    )
    .unwrap();
    let frame = LocalFrame::at(TILE.centre());
    let [east_wall, _] = frame.to_metres(TILE.to_mercator([step(10.0), 0]));
    let address = [east_wall + 0.8, 0.0];
    assert_eq!(
        building_id(&final_answer(&release, address, true)),
        json!(format!("{HOUSE:016x}"))
    );
    std::fs::remove_dir_all(root).unwrap();
}
