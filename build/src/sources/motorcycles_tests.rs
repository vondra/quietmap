//! Tests for `motorcycles`.

use super::*;

fn iso(code: &[u8; 2]) -> u16 {
    u16::from_le_bytes(*code)
}

/// Thailand rides motorcycles daily: about 39 % of a tertiary road's vehicles, three quarters
/// of it on secondary roads and almost none on motorways; Germany a little over 1 % on any
/// road; a country without a table entry 1 %.
#[test]
fn a_country_rides_motorcycles_as_its_fleet_says() {
    let tables = SourceTables::test_fixture();
    let thai = country_share(tables, iso(b"TH"), 4);
    assert!((0.35..0.43).contains(&thai), "{thai}");
    assert!((country_share(tables, iso(b"TH"), 3) / thai - 0.75).abs() < 0.03);
    assert!(country_share(tables, iso(b"TH"), 0) < 0.06);
    let german = country_share(tables, iso(b"DE"), 2);
    assert!((0.008..0.02).contains(&german), "{german}");
    assert_eq!(country_share(tables, iso(b"ZZ"), 4), 0.01);
}

/// The square's counted rows decide where enough of them count motorcycles: their own group
/// first, else the whole square scaled to the class.
#[test]
fn counted_rows_of_the_square_decide() {
    let tables = SourceTables::test_fixture();
    let mut local = LocalMotorcycles::default();
    assert_eq!(local.share(tables, 4, iso(b"TH")), None);
    for _ in 0..12 {
        local.add(4, [300.0, 50.0, 30.0, 620.0]);
    }
    assert!((local.share(tables, 9, iso(b"TH")).unwrap() - 0.62).abs() < 1e-9);
    assert_eq!(local.share(tables, 3, iso(b"TH")), None);
    for _ in 0..8 {
        local.add(2, [600.0, 50.0, 50.0, 300.0]);
    }
    let secondary = local.share(tables, 3, iso(b"TH")).unwrap();
    assert!(secondary > 0.3 && secondary < 0.5, "{secondary}");
    assert!(counted(1113, 15));
    assert!(counted(20, 0));
    assert!(!counted(0, 15));
}

/// Each year's committed table reads as the run will read it: no repeated country, no
/// overlapping region, shares and daily use between zero and one.
#[test]
fn every_year_motorcycle_table_reads_as_a_country_table() {
    for year in ["2024", "2026"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../years/tables/{year}/motorcycle-share.json"));
        let table: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let shares =
            crate::source_tables::CountryTable::<[f64; 2]>::fixture(&table["rows"].to_string());
        assert!(
            shares
                .values()
                .flatten()
                .all(|value| (0.0..=1.0).contains(value)),
            "{year}"
        );
        assert!(shares.get(*b"TH").unwrap()[0] > 0.3, "{year}");
    }
}

mod observation_tests {
    #[test]
    fn one_station_split_into_many_pieces_is_one_sample() {
        let mut local = super::super::LocalMotorcycles::default();
        for _ in 0..30 {
            local.add_observation(1, "one station", 4, [90.0, 0.0, 0.0, 10.0]);
        }
        assert_eq!(
            local.share(
                crate::source_tables::SourceTables::test_fixture(),
                4,
                u16::from_le_bytes(*b"DE")
            ),
            None
        );
        for i in 1..10 {
            local.add_observation(1, &format!("station {i}"), 4, [90.0, 0.0, 0.0, 10.0]);
        }
        assert_eq!(
            local.share(
                crate::source_tables::SourceTables::test_fixture(),
                4,
                u16::from_le_bytes(*b"DE")
            ),
            Some(0.1)
        );
    }
}
