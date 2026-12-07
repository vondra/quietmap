//! Military fields: who emits, with whose shots, once for a field wherever its parts lie.

use super::*;
use crate::sources::facilities::parse_tags;
use physics::emission::shooting::WeaponClass;

const TYPICAL_SHOTS: f64 = 400_000.0;
/// The side of the record that tells the typical range, in degrees at the equator: 1.11 km.
const TYPICAL_SIDE: f64 = 0.01;

/// The year's ranges: `records` and, far from every test's field, the counted record that makes
/// the typical range.
pub(crate) fn ranges(records: serde_json::Value) -> Ranges {
    let class = |single_shot_dba: f64| WeaponClass {
        single_shot_dba,
        spectrum_db: [0.0; physics::bands::BANDS],
    };
    let classes = [
        ("rifle", 139.0),
        ("pistol", 133.6),
        ("shotgun", 134.8),
        ("howitzer", 163.1),
    ];
    let mut records: Vec<RangeRecord> = serde_json::from_value(records).unwrap();
    records.push(record(serde_json::json!({
        "name": "Counted", "outlines": [square(100.0, 0.0, TYPICAL_SIDE)],
        "shots_per_year": TYPICAL_SHOTS, "shots_from": "its publisher",
    })));
    let classes = classes.map(|(name, level)| (name.to_string(), class(level)));
    Ranges::of(classes.into_iter(), records).unwrap()
}

fn record(fields: serde_json::Value) -> RangeRecord {
    let mut row = serde_json::json!({
        "name": "Field", "country": "NO", "weapons": ["rifle"], "publisher": "Publisher",
        "url": "https://example.org", "licence": "l", "published": "w",
    });
    for (key, value) in fields.as_object().unwrap() {
        row[key] = value.clone();
    }
    serde_json::from_value(row).unwrap()
}

/// A square outline of `side` degrees with its south-west corner at (`lon`, `lat`).
pub(crate) fn square(lon: f64, lat: f64, side: f64) -> Vec<[f64; 2]> {
    rectangle(lon, lat, side, side)
}

fn rectangle(lon: f64, lat: f64, width: f64, height: f64) -> Vec<[f64; 2]> {
    vec![
        [lon, lat],
        [lon + width, lat],
        [lon + width, lat + height],
        [lon, lat + height],
    ]
}

pub(crate) fn mapped(id: i64, military: &str, outline: &[[f64; 2]]) -> IndustrialRow {
    let ring = RangeRecord::ring(outline);
    let (x, y) = ring.iter().fold((0i64, 0i64), |(x, y), &(gx, gy)| {
        (x + i64::from(gx), y + i64::from(gy))
    });
    let count = ring.len() as i64;
    IndustrialRow {
        osm_kind: "way".into(),
        osm_id: id,
        centroid: ((x / count) as i32, (y / count) as i32),
        source_type: SOURCE_MILITARY_RANGE,
        site_subtype: 0,
        name: String::new(),
        rated_power_kw: None,
        ring,
        holes: Vec::new(),
        area_m2: None,
        nace: None,
        tags: parse_tags(&format!(r#"{{"military":"{military}"}}"#)),
        suppressed: false,
        source_id: 0,
    }
}

/// The shots a year of each mapped field that emits, by its element's id; the records' own
/// fields under their names.
fn shots(fields: &Fields) -> Vec<(String, f64)> {
    let way = |id: i64| group_key(&["industry", "way", &id.to_string()]);
    let mut shots: Vec<(String, f64)> = (fields.fields.iter())
        .map(|field| {
            let id = (0..100).find(|&id| way(id) == field.group_key);
            let name = id.map_or(field.name.clone(), |id| id.to_string());
            // To three figures: an outline's area is its rounded cells'.
            let step = 10f64.powf(field.shots_per_year.log10().floor() - 2.0);
            (name, ((field.shots_per_year / step).round() * step).round())
        })
        .filter(|(name, _)| name != "Counted")
        .collect();
    shots.sort_by(|a, b| a.0.cmp(&b.0));
    shots
}

fn named(shots: &[(&str, f64)]) -> Vec<(String, f64)> {
    (shots.iter().map(|&(name, shots)| (name.to_string(), shots))).collect()
}

/// Every piece of the fields in the squares their parts meet, as the sources of a square keep them:
/// those of its own tiles.
fn pieces(fields: &Fields) -> Vec<Converted> {
    let mut all = Vec::new();
    for &square in fields.by_square.keys() {
        let mut out = Vec::new();
        fields.convert(square, &mut out);
        all.extend(
            out.into_iter()
                .filter(|piece| Square::of(piece.tile) == square),
        );
    }
    all
}

/// A piece's share of its field's shots: its day level under the field's.
fn share(field: &Field, piece: &Converted) -> f64 {
    let level = |bands: &[f64; physics::bands::BANDS]| {
        physics::emission::spectrum::a_weighted_level_db(bands)
    };
    physics::bands::energy(
        level(&piece.attribute.emission[0]) - level(&field.sound.band_levels_db()[0]),
    )
}

/// A range and a training area the size of the typical range or larger fire its shots, by day; a
/// smaller one fires fewer by its area (a lane a hundredth of the typical range's area a
/// hundredth of its shots). A danger area (Gaza's ceasefire line, the Korean demilitarised zone)
/// emits nothing, nor does a factory or an untagged military site here.
#[test]
fn a_field_without_a_record_is_typical_for_its_size_and_a_danger_area_is_silent() {
    let rows = vec![
        mapped(1, "range", &square(14.0, 0.0, TYPICAL_SIDE)),
        mapped(2, "training_area", &square(15.0, 0.0, 0.3)),
        mapped(3, "range", &square(16.0, 0.0, TYPICAL_SIDE / 10.0)),
        mapped(4, "danger_area", &square(17.0, 0.0, 0.3)),
        mapped(5, "base", &square(18.0, 0.0, 0.3)),
        IndustrialRow {
            source_type: 3,
            ..mapped(6, "range", &square(19.0, 0.0, 0.3))
        },
    ];
    let ranges = ranges(serde_json::json!([]));
    let fields = Fields::resolve(rows, &ranges).unwrap();
    assert_eq!(
        shots(&fields),
        named(&[
            ("1", TYPICAL_SHOTS),
            ("2", TYPICAL_SHOTS),
            ("3", TYPICAL_SHOTS / 100.0)
        ])
    );
    let lane = (fields.fields.iter())
        .find(|field| field.shots_per_year < TYPICAL_SHOTS / 2.0)
        .unwrap();
    assert_eq!(lane.sound.night_offset_db, -50.0);
    let display = lane.display();
    assert_eq!(serde_json::json!(display[13]), serde_json::json!(true));
    assert_eq!(display[1], serde_json::json!("military_range"));
}

/// A field emits its shots once: a lane mapped inside a training area is a part of it; whatever
/// is mapped inside a record's own outline is the record's, however large; of two equal outlines
/// one emits; a range in a field's hole (an enclave) is no part of it; a lane inside a field that
/// is itself a part of another is no orphan.
#[test]
fn a_field_emits_its_shots_once() {
    let typical = ranges(serde_json::json!([]));
    let lane = square(14.04, 0.04, 0.002);
    let field_and_lane = vec![
        mapped(1, "training_area", &square(14.0, 0.0, 0.1)),
        mapped(2, "range", &lane),
    ];
    let fields = Fields::resolve(field_and_lane, &typical).unwrap();
    assert_eq!(shots(&fields), named(&[("1", TYPICAL_SHOTS)]));

    let published = ranges(serde_json::json!([{
        "name": "Published", "country": "NO", "weapons": ["rifle"], "shots_per_year": 650000.0,
        "shots_from": "its permit", "outlines": [square(14.03, 0.03, 0.03)],
        "publisher": "Publisher", "url": "https://example.org", "licence": "l", "published": "w",
    }]));
    let around = vec![
        mapped(1, "training_area", &square(14.035, 0.035, 0.04)),
        mapped(2, "range", &lane),
    ];
    let fields = Fields::resolve(around, &published).unwrap();
    assert_eq!(shots(&fields), named(&[("Published", 650_000.0)]));

    let twins = vec![
        mapped(1, "range", &square(14.0, 0.0, 0.05)),
        mapped(2, "range", &square(14.0, 0.0, 0.05)),
    ];
    let fields = Fields::resolve(twins, &typical).unwrap();
    assert_eq!(shots(&fields), named(&[("1", TYPICAL_SHOTS)]));

    let mut hollow = mapped(1, "training_area", &square(14.0, 0.0, 0.1));
    hollow.holes = vec![RangeRecord::ring(&square(14.03, 0.03, 0.02))];
    let enclave = vec![hollow, mapped(2, "range", &lane)];
    let fields = Fields::resolve(enclave, &typical).unwrap();
    let lane_shots = (TYPICAL_SHOTS * (0.002f64 / TYPICAL_SIDE).powi(2)).round();
    assert_eq!(
        shots(&fields),
        named(&[("1", TYPICAL_SHOTS), ("2", lane_shots)])
    );
    // No shot is fired from the enclave (a cell at its edge stands within a cell of the edge).
    let hole = PreparedRing::new(&RangeRecord::ring(&square(14.031, 0.031, 0.018))).unwrap();
    let in_hole = |piece: &Converted| {
        let (lat, lon) = piece.tile.global(piece.ends[0]).to_mercator().to_degrees();
        hole.contains(degrees_to_z30(lat, lon))
    };
    let field = &fields.fields[0];
    let of_field: Vec<Converted> = (pieces(&fields).into_iter())
        .filter(|piece| piece.attribute.group_key == field.group_key)
        .collect();
    assert!(of_field.len() > 50 && !of_field.iter().any(in_hole));

    let nested_twice = vec![
        mapped(1, "training_area", &square(14.0, 0.0, 0.2)),
        mapped(2, "training_area", &square(14.02, 0.02, 0.1)),
        mapped(3, "range", &lane),
    ];
    let fields = Fields::resolve(nested_twice, &typical).unwrap();
    assert_eq!(shots(&fields), named(&[("1", TYPICAL_SHOTS)]));
}

/// A field is one decision wherever its points lie. The parts of one element share its shots by
/// their areas though they lie squares apart; a field 333 km long and 550 m wide is written in
/// every square it lies in, its shares making the whole; and a lane at its far end, two squares
/// from its centre's, is a part of it.
#[test]
fn a_field_is_decided_once_wherever_its_points_lie() {
    let typical = ranges(serde_json::json!([]));
    let apart = vec![
        mapped(7, "range", &square(14.0, 0.0, 2.0 * TYPICAL_SIDE)),
        mapped(7, "range", &square(17.0, 0.0, TYPICAL_SIDE)),
    ];
    let fields = Fields::resolve(apart, &typical).unwrap();
    assert_eq!(shots(&fields), named(&[("7", TYPICAL_SHOTS)]));
    let field = &fields.fields[0];
    let (mut west, mut east) = (0.0, 0.0);
    let of_field = |piece: &Converted| piece.attribute.group_key == field.group_key;
    for piece in pieces(&fields).into_iter().filter(of_field) {
        let (_, lon) = piece.tile.global(piece.ends[0]).to_mercator().to_degrees();
        *(if lon < 15.0 { &mut west } else { &mut east }) += share(field, &piece);
    }
    assert!(
        (west - 0.8).abs() < 0.01 && (east - 0.2).abs() < 0.01,
        "{west} {east}"
    );

    let long = vec![
        mapped(1, "training_area", &rectangle(14.0, 0.2, 3.0, 0.005)),
        mapped(2, "range", &square(16.95, 0.201, 0.002)),
    ];
    let fields = Fields::resolve(long, &typical).unwrap();
    assert_eq!(shots(&fields), named(&[("1", TYPICAL_SHOTS)]));
    let field = &fields.fields[0];
    let mut written = pieces(&fields);
    written.retain(|piece| piece.attribute.group_key == field.group_key);
    let squares: std::collections::BTreeSet<Square> =
        (written.iter().map(|piece| Square::of(piece.tile))).collect();
    let across: Vec<u32> = squares.iter().map(|square| square.x).collect();
    assert_eq!(across, [275, 276, 277, 278, 279, 280]);
    let whole: f64 = written.iter().map(|piece| share(field, piece)).sum();
    assert!((whole - 1.0).abs() < 0.01, "{whole}");
}

/// A field larger than the 2,147 km2 an industrial site's area holds (a desert range of
/// 12,000 km2) has a display its tile can store, its area in km2.
#[test]
fn the_largest_field_has_a_display_its_tile_holds() {
    let typical = ranges(serde_json::json!([]));
    let desert = vec![mapped(1, "range", &rectangle(14.0, 0.2, 2.0, 0.5))];
    let fields = Fields::resolve(desert, &typical).unwrap();
    let field = &fields.fields[0];
    assert!(field.area_m2 > 1.2e10);
    let attribute = Attribute {
        layer: Layer::Industry,
        height_m: SHOT_HEIGHT_M,
        ground_percent: GROUND_FROM_TERRAIN,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: field.group_key,
        emission: field.sound.band_levels_db(),
        display: field.display(),
    };
    let piece = tiles::sources::Piece {
        ends: [[0, 0]; 2],
        attribute: 0,
    };
    assert!(!tiles::sources::encode(&[piece], &[attribute], &[]).is_empty());
    let km2 = serde_json::json!((field.area_m2 / 1e4).round() / 100.0);
    assert_eq!(serde_json::json!(field.display()[17]), km2);
    assert_eq!(field.display()[2], serde_json::Value::Null);
}

/// A record of a mapped range is found by its place: the field takes its firing days, hours and
/// weapons, and a typical range's shots where the record tells none (a regiment's notices). An
/// hour without firing has no shot. A place in no emitting field, or two records of one field,
/// stop the build.
#[test]
fn a_record_is_of_the_mapped_field_its_place_lies_in() {
    let rows = || {
        vec![
            mapped(1, "training_area", &square(13.9, 0.0, 0.1)),
            mapped(2, "range", &square(15.0, 0.0, TYPICAL_SIDE)),
        ]
    };
    let notices = |place: [f64; 2], name: &str| {
        serde_json::json!({
            "name": name, "country": "CZ", "place": place, "weapons": ["rifle", "howitzer"],
            "firing_days": 166, "period_shares": [0.9, 0.1, 0.0], "publisher": "Regiment",
            "url": "https://example.org/notices", "licence": "l", "published": "w",
        })
    };
    let one = ranges(serde_json::json!([notices([13.94, 0.05], "Notices")]));
    let fields = Fields::resolve(rows(), &one).unwrap();
    let field = (fields.fields.iter())
        .find(|field| field.record.is_some_and(|record| record.name == "Notices"))
        .unwrap();
    assert_eq!(field.shots_per_year, TYPICAL_SHOTS);
    let per_day = TYPICAL_SHOTS / 365.0;
    let hundredth = |value: f64| (value * 100.0).round() / 100.0;
    assert_eq!(
        serde_json::json!(field.display()[9..]),
        serde_json::json!([
            [hundredth(0.9 * per_day), hundredth(0.1 * per_day), 0.0],
            [0.02284, 0.00762, 0.0],
            "rifle;howitzer",
            166,
            true,
            "Regiment",
            "https://example.org/notices",
            null,
            hundredth(field.area_m2 / 1e6)
        ])
    );
    assert_eq!(shots(&fields).len(), 2);

    let nowhere = ranges(serde_json::json!([notices([20.0, 0.05], "Notices")]));
    assert!(Fields::resolve(rows(), &nowhere).is_err_and(|e| e.contains("no emitting field")));
    let twice = ranges(serde_json::json!([
        notices([13.94, 0.05], "Notices"),
        notices([13.95, 0.05], "Other notices")
    ]));
    assert!(Fields::resolve(rows(), &twice).is_err_and(|e| e.contains("one field")));
}
