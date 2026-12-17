//! Tests for `building_plant`.

use super::*;
use physics::emission::settlement::plant_sound_power;

fn iso(code: &[u8; 2]) -> u16 {
    u16::from_le_bytes(*code)
}

/// A Prague home (2,640 heating degree days, 40 cooling): 6 % of heat pumps at 0.49 of the
/// hours, 16 % of air conditioners an hour a month; 12 dB under dev4's 57 dB(A) by day.
/// Bangkok's (3,830 cooling): 29 % of units 5.7 hours a day, louder in the evening.
#[test]
fn homes_carry_their_countrys_units_at_their_climates_hours() {
    let tables = SourceTables::test_fixture();
    let prague = plant_sound_power(
        &dwelling_plant(
            tables,
            iso(b"CZ"),
            DegreeDays {
                heating: 2_640.0,
                cooling: 40.0,
            },
        ),
        1.0,
    )
    .unwrap();
    assert!((prague.day_dba - 45.0).abs() < 0.1, "{prague:?}");
    assert!(prague.night_offset_db.abs() < 0.5);
    let bangkok = plant_sound_power(
        &dwelling_plant(
            tables,
            iso(b"TH"),
            DegreeDays {
                heating: 0.0,
                cooling: 3_830.0,
            },
        ),
        1.0,
    )
    .unwrap();
    assert!((bangkok.day_dba - 50.8).abs() < 0.1, "{bangkok:?}");
    assert!(bangkok.evening_offset_db > 1.0 && bangkok.night_offset_db < -2.0);
    // Dubai runs its units 12.8 hours a day; a Houston home's central condenser rules.
    let dubai = dwelling_plant(
        tables,
        iso(b"AE"),
        DegreeDays {
            heating: 0.0,
            cooling: 3_430.0,
        },
    );
    assert!((dubai[1].running[0] - 12.8 / 24.0 * 1.1).abs() < 1e-9);
    let houston = dwelling_plant(
        tables,
        iso(b"US"),
        DegreeDays {
            heating: 700.0,
            cooling: 2_100.0,
        },
    );
    assert!(houston[2].units_per_dwelling > 0.6 && houston[2].lw_dba == 68.0);
}

mod regional_defaults_tests {
    use super::super::*;
    use crate::source_tables::CountryTable;
    #[test]
    fn missing_country_uses_its_region_before_the_world_default() {
        let tables = SourceTables {
            plants: CountryTable::fixture(
                r#"[
                {"country":"GB","value":{"heating_units":0.02,"cooling_units":0.04,"central_share":0,"cooling_hours":null}},
                {"countries":["GB","NO"],"value":{"heating_units":0.32,"cooling_units":0.04,"central_share":0,"cooling_hours":null}}
            ]"#,
            ),
            service_cooling: CountryTable::fixture(
                r#"[{"country":"GB","value":0.225},{"countries":["GB","NO"],"value":0.0815}]"#,
            ),
            ..SourceTables::fixture_owned()
        };
        assert_eq!(
            country_plant(&tables, u16::from_le_bytes(*b"GB")).heating_units,
            0.02
        );
        assert_eq!(
            country_plant(&tables, u16::from_le_bytes(*b"NO")).heating_units,
            0.32
        );
        assert_eq!(
            cooled_service_share(&tables, u16::from_le_bytes(*b"NO")),
            0.0815
        );
        assert_eq!(
            country_plant(&tables, u16::from_le_bytes(*b"ZZ")).cooling_units,
            0.16
        );
        assert_eq!(
            cooled_service_share(&tables, u16::from_le_bytes(*b"ZZ")),
            0.847
        );
        assert_eq!(country_plant(&tables, 0).heating_units, 0.0);
    }
}
