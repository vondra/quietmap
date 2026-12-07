//! The year's weapon classes and range records: the civilian pilots, the typical range, and what
//! a record must be before it emits.

use super::*;
use crate::year::YearInputs;
use physics::emission::shooting::{BY_DAY, CIVILIAN_SHOTS_PER_YEAR, shooting_sound_power};

fn classes() -> impl Iterator<Item = (String, WeaponClass)> {
    let class = WeaponClass {
        single_shot_dba: 139.0,
        spectrum_db: [0.0; BANDS],
    };
    ["rifle", "pistol", "shotgun", "howitzer"]
        .into_iter()
        .map(move |name| (name.to_string(), class))
}

/// A counted field with its own outline: a square of `side` degrees at the equator.
fn counted(name: &str, shots_per_year: f64, side: f64) -> serde_json::Value {
    serde_json::json!({
        "name": name, "country": "NO", "weapons": ["rifle"], "shots_per_year": shots_per_year,
        "shots_from": "its publisher", "publisher": "p", "url": "u", "licence": "l",
        "published": "w",
        "outlines": [[[10.0, 0.0], [10.0 + side, 0.0], [10.0 + side, side], [10.0, side]]],
    })
}

fn read(rows: Vec<serde_json::Value>) -> Result<Ranges, String> {
    let records = rows
        .into_iter()
        .map(|row| serde_json::from_value(row).unwrap());
    Ranges::of(classes(), records.collect())
}

/// The civilian classes moved out of the code into the year's table still give the w7-sources
/// pilots at 20,000 shots a year: rifle 110.0, shotgun 105.8, pistol 104.6 dB(A). The committed
/// records are valid, and their typical range is the two counted fields' middle: 650,000 and 2.98
/// million shots, 0.71 and 0.35 km2.
#[test]
fn the_committed_tables_reproduce_the_pilots_and_the_typical_range() {
    let ranges = Ranges::read(&YearInputs::product_tables()).unwrap();
    for (class, pilot_dba) in [("rifle", 110.0), ("shotgun", 105.8), ("pistol", 104.6)] {
        let sound = shooting_sound_power(&ranges.weapons[class], CIVILIAN_SHOTS_PER_YEAR, BY_DAY);
        assert!((sound.unwrap().day_dba - pilot_dba).abs() < 0.05, "{class}");
    }
    let shots = ranges.typical_shots_per_year;
    assert!(
        (shots - (650_000.0f64 * 2_980_000.0).sqrt()).abs() < 1.0,
        "{shots}"
    );
    let km2 = ranges.typical_area_m2 / 1e6;
    assert!((0.49..0.51).contains(&km2), "{km2}");
}

/// The typical range is the middle of the counted small-arms records with their own outline, in
/// shots and in area apart; between two middle ones their geometric mean. A count without an
/// outline, or a counted howitzer field, tells nothing of it; without any there is no table.
#[test]
fn the_typical_range_is_the_median_of_the_counted_fields() {
    let typical = |rows: Vec<serde_json::Value>| {
        read(rows).map(|ranges| (ranges.typical_shots_per_year, ranges.typical_area_m2))
    };
    let (shots, area) = typical(vec![
        counted("a", 9e5, 0.01),
        counted("b", 1e5, 0.03),
        counted("c", 4e5, 0.02),
    ])
    .unwrap();
    assert_eq!(shots, 4e5);
    let (_, small) = typical(vec![counted("a", 1e5, 0.01)]).unwrap();
    assert!((area / small - 4.0).abs() < 0.01, "{area} {small}");
    let (shots, area) = typical(vec![counted("a", 1e5, 0.01), counted("b", 4e5, 0.04)]).unwrap();
    assert_eq!(shots, 2e5);
    assert!((area / small - 4.0).abs() < 0.01);

    let mut placed = counted("p", 9e9, 0.01);
    placed["outlines"] = serde_json::json!([]);
    placed["place"] = serde_json::json!([10.0, 0.0]);
    let mut gun = counted("g", 9e9, 0.01);
    gun["weapons"] = serde_json::json!(["howitzer"]);
    let with_others = typical(vec![counted("a", 1e5, 0.01), placed.clone(), gun.clone()]);
    assert_eq!(with_others.unwrap().0, 1e5);
    assert!(typical(vec![placed, gun]).is_err());
}

/// A record emits only when it is whole: a known weapon, one way to find it, a count that is a
/// number and says where it comes from, shares that are shares, days of a year, an outline that
/// is an outline, a name of its own.
#[test]
fn a_record_is_checked_before_it_emits() {
    let change = |change: fn(&mut serde_json::Value)| {
        let mut row = counted("field", 1000.0, 0.01);
        change(&mut row);
        read(vec![row, counted("typical", 1e5, 0.01)])
    };
    assert!(change(|_| ()).is_ok());
    let refused: [fn(&mut serde_json::Value); 15] = [
        |row| row["weapons"] = serde_json::json!(["trebuchet"]),
        |row| row["weapons"] = serde_json::json!([]),
        |row| row["shots_per_year"] = serde_json::json!(0.0),
        |row| row["shots_from"] = serde_json::Value::Null,
        |row| row["shots_per_year"] = serde_json::Value::Null,
        |row| row["place"] = serde_json::json!([10.0, 0.0]),
        |row| row["outlines"] = serde_json::json!([]),
        |row| row["outlines"] = serde_json::json!([[[10.0, 0.0], [10.1, 0.0]]]),
        // A bow tie crosses itself; a ring that names a point twice is no ring.
        |row| {
            row["outlines"] =
                serde_json::json!([[[10.0, 0.0], [10.1, 0.1], [10.1, 0.0], [10.0, 0.1]]])
        },
        |row| {
            row["outlines"] =
                serde_json::json!([[[10.0, 0.0], [10.1, 0.0], [10.1, 0.1], [10.0, 0.0]]])
        },
        |row| row["outlines"] = serde_json::json!([[[10.0, 0.0], [10.1, 0.0], [10.1, 95.0]]]),
        |row| row["period_shares"] = serde_json::json!([0.5, 0.2, 0.1]),
        |row| row["period_shares"] = serde_json::json!([1.2, -0.2, 0.0]),
        |row| row["firing_days"] = serde_json::json!(400),
        |row| row["name"] = serde_json::json!("typical"),
    ];
    for (at, refuse) in refused.into_iter().enumerate() {
        assert!(change(refuse).is_err(), "change {at}");
    }
    // A late schedule is a schedule; a record without a count is typical, of small arms only.
    assert!(change(|row| row["period_shares"] = serde_json::json!([0.0, 1.0, 0.0])).is_ok());
    let uncounted = |weapons: serde_json::Value| {
        let mut row = counted("notices", 1.0, 0.01);
        row["shots_per_year"] = serde_json::Value::Null;
        row["shots_from"] = serde_json::Value::Null;
        row["weapons"] = weapons;
        read(vec![row, counted("typical", 1e5, 0.01)])
    };
    assert!(uncounted(serde_json::json!(["rifle", "howitzer"])).is_ok());
    assert!(uncounted(serde_json::json!(["howitzer", "rifle"])).is_err());
    // The civilian ranges need their three classes.
    let rifle_only = Ranges::of(classes().take(1), Vec::new());
    assert!(rifle_only.is_err_and(|error| error.contains("pistol")));
}
