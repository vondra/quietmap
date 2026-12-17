//! Tests for `road`.

use super::*;

#[test]
fn a_rows_buses_keep_their_timetables_shares_beside_its_lorries() {
    let tables = SourceTables::test_fixture();
    let lorries = [0.793, 0.064, 0.143];
    let close =
        |a: [f64; PERIODS], b: [f64; PERIODS]| (0..PERIODS).all(|p| (a[p] - b[p]).abs() < 1e-12);
    assert!(close(with_buses(tables, lorries, 300.0, 0.0), lorries));
    assert!(close(
        with_buses(tables, lorries, 300.0, 300.0),
        tables.bus_model.period_shares
    ));
    let half: [f64; PERIODS] =
        std::array::from_fn(|p| 0.5 * (lorries[p] + tables.bus_model.period_shares[p]));
    assert!(close(with_buses(tables, lorries, 300.0, 150.0), half));
    assert_eq!(with_buses(tables, lorries, 0.0, 0.0), [0.0; PERIODS]);
}

/// A row's trolleybuses drive on their wires in every period, whatever share of its medium and
/// heavy vehicles they are; its lorries, diesel buses and motorcycles burn fuel.
#[test]
fn a_rows_trolleybuses_drive_on_electricity() {
    let tables = SourceTables::test_fixture();
    let lorries = [0.793, 0.064, 0.143];
    // 100 medium lorries and 300 two-axle buses, 150 of them trolleybuses; 50 heavy lorries
    // and 150 articulated buses, 75 of them trolleybuses.
    let daily = [5_000.0, 400.0, 200.0, 50.0];
    let shares = [
        lorries,
        with_buses(tables, lorries, 400.0, 300.0),
        with_buses(tables, lorries, 200.0, 150.0),
        lorries,
    ];
    let electric = electric_shares(tables, 0.2, (daily, &shares), [150.0, 75.0]);
    for period in 0..PERIODS {
        assert_eq!(electric[0][period], 0.2);
        assert_eq!(electric[3][period], 0.0);
        for (category, trolleybuses) in [(1, 150.0), (2, 75.0)] {
            let vehicles = daily[category] * shares[category][period];
            let wired = trolleybuses * tables.bus_model.period_shares[period];
            assert!((electric[category][period] * vehicles - wired).abs() < 1e-9);
        }
    }
    assert_eq!(
        electric_shares(tables, 0.0, (daily, &shares), [0.0; 2]),
        [[0.0; PERIODS]; 4]
    );
}

/// A prior secondary or tertiary row in a country with representative counts takes its
/// country's cell and split; counted rows, other classes, rows a dataset filled and other
/// countries keep their flows.
#[test]
fn class_priors_of_secondary_and_tertiary_roads_take_their_countrys_cell() {
    let tables = SourceTables::test_fixture();
    let cz = u16::from_le_bytes(*b"CZ");
    let estimated = ALL_CATEGORIES_ESTIMATED;
    // dev4's urban tertiary prior: 2,562 a day, 3.2 % medium, 4.8 % heavy, 1 % motorcycles.
    let prior = [2_331.4, 82.0, 123.0, 25.6];
    let village = country_flows(tables, prior, 4, 2, cz, PRIOR_SOURCE_ID, estimated);
    assert!(
        (village.iter().sum::<f64>() - 962.0).abs() < 1e-6,
        "{village:?}"
    );
    assert!((village[1] - 962.0 * 0.0338).abs() < 1e-6);
    assert!((village[2] - 962.0 * 0.0192).abs() < 1e-6);
    assert!((village[3] - 25.6 * 962.0 / 2_562.0).abs() < 1e-6);
    let se = u16::from_le_bytes(*b"SE");
    let rural = country_flows(tables, prior, 3, 1, se, PRIOR_SOURCE_ID, estimated);
    assert!((rural.iter().sum::<f64>() - 2_562.0 * 844.0 / 2_061.0).abs() < 1e-6);
    assert_eq!(
        country_flows(tables, prior, 4, 2, cz, 20, 0),
        prior,
        "counted"
    );
    assert_eq!(
        country_flows(tables, prior, 4, 2, cz, 11, estimated),
        prior,
        "service tree"
    );
    assert_eq!(
        country_flows(tables, prior, 4, 2, cz, 1041, estimated),
        prior,
        "a dataset's split"
    );
}

#[test]
fn a_historical_preparation_prior_is_rescaled_from_its_own_admitted_baseline() {
    let mut tables = SourceTables::fixture_owned();
    tables.road_preparation_priors[1] = [800.0; 3];
    let flows = country_flows(
        &tables,
        [720.0, 20.0, 40.0, 20.0],
        4,
        2,
        u16::from_le_bytes(*b"CZ"),
        PRIOR_SOURCE_ID,
        15,
    );
    assert_eq!(flows.iter().sum::<f64>().round(), 962.0);
}

/// A guessed split keeps the flow and the motorcycles and takes the counted medium and heavy
/// shares: a world-prior urban primary falls from 15.2 % to 7.5 %, a Kazakh residential street
/// from 37 % to the service tree's 3 %, a rural motorway link reads its motorway.
#[test]
fn guessed_splits_take_the_counted_shares_of_their_class() {
    let tables = SourceTables::test_fixture();
    let de = u16::from_le_bytes(*b"DE");
    let estimated = ALL_CATEGORIES_ESTIMATED;
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let primary = [8_486.0, 610.0, 910.0, 200.0];
    let urban = country_flows(tables, primary, 2, 2, de, PRIOR_SOURCE_ID, estimated);
    let total: f64 = primary.iter().sum();
    assert!(close(urban.iter().sum::<f64>(), total), "{urban:?}");
    assert!(close(urban[1], total * 0.012) && close(urban[2], total * 0.063));
    assert!(close(urban[3], 200.0));
    let kz = u16::from_le_bytes(*b"KZ");
    let street = [600.0, 40.0, 330.0, 30.0];
    let local = country_flows(tables, street, 5, 2, kz, 9398, estimated);
    assert!(close(local[1], 10.0) && close(local[2], 20.0), "{local:?}");
    let link = country_flows(tables, primary, 10, 1, de, PRIOR_SOURCE_ID, estimated);
    assert!(close(link[2], total * 0.102));
    let unknown = country_flows(tables, primary, 2, 0, de, PRIOR_SOURCE_ID, estimated);
    assert!(close(unknown[2], total * 0.071));
    let mopeds = country_flows(tables, [10.0, 0.0, 0.0, 990.0], 2, 2, de, 9873, estimated);
    assert!(
        close(mopeds[0], 0.0) && close(mopeds[3], 990.0),
        "{mopeds:?}"
    );
}

/// Heavy and medium vehicles (lorries and buses over 3.5 t) keep to 80 km/h unless their
/// country lets them faster.
#[test]
fn heavy_vehicles_keep_their_countrys_limit() {
    let tables = SourceTables::test_fixture();
    let code = |iso: &[u8; 2]| u16::from_le_bytes(*iso);
    assert_eq!(heavy_speed(tables, 130.0, false, code(b"DE")), 80.0);
    assert_eq!(heavy_speed(tables, 113.0, false, code(b"US")), 105.0);
    assert_eq!(heavy_speed(tables, 60.0, false, code(b"US")), 60.0);
    assert_eq!(heavy_speed(tables, 130.0, false, code(b"FR")), 90.0);
}

#[test]
fn countries_drive_their_battery_electric_shares() {
    let tables = SourceTables::test_fixture();
    let code = |iso: &[u8; 2]| u16::from_le_bytes(*iso);
    assert!((electric_share(tables, code(b"NO")) - 0.2764).abs() < 1e-12);
    assert!((electric_share(tables, code(b"DE")) - 0.0337).abs() < 1e-12);
    assert_eq!(electric_share(tables, code(b"CZ")), 0.0, "not listed");
}

#[test]
fn untagged_speeds_follow_the_country_and_built_up_density() {
    let tables = SourceTables::test_fixture();
    let cz = u16::from_le_bytes(*b"CZ");
    assert_eq!(default_speed(tables, 0, cz, 0).0, 130.0);
    assert_eq!(default_speed(tables, 1, cz, 0).0, 110.0, "Czech motorroads");
    assert_eq!(
        default_speed(tables, 1, cz, 2),
        (50.0, "country_legal_default"),
        "a trunk through a town"
    );
    assert_eq!(default_speed(tables, 1, cz, 1).0, 110.0);
    assert_eq!(
        default_speed(tables, 3, cz, 2),
        (50.0, "country_legal_default")
    );
    assert_eq!(default_speed(tables, 3, cz, 1).0, 90.0);
    assert_eq!(
        default_speed(tables, 3, cz, 0),
        (50.0, "default_by_class"),
        "unknown density keeps the class default"
    );
    assert_eq!(
        default_speed(tables, 5, cz, 2),
        (30.0, "default_by_class"),
        "local streets keep the class default"
    );
    assert_eq!(default_speed(tables, 0, 0, 0), (100.0, "default_by_class"));
    // Without a legal limit a main class takes its signs: the United States' rural primary
    // roads 89 km/h (55 mph), Brazil's urban ones 60; its local streets keep the class default.
    let us = u16::from_le_bytes(*b"US");
    assert_eq!(default_speed(tables, 2, us, 1), (89.0, "tagged_median"));
    assert_eq!(default_speed(tables, 9, us, 1), (80.0, "tagged_median"));
    assert_eq!(default_speed(tables, 5, us, 2), (30.0, "default_by_class"));
    let br = u16::from_le_bytes(*b"BR");
    assert_eq!(default_speed(tables, 2, br, 2), (60.0, "tagged_median"));
    assert_eq!(default_speed(tables, 2, br, 1), (80.0, "tagged_median"));
}

/// A road's shares for the popup weigh each category's by its vehicles: a German Landesstrasse
/// with one lorry in ten runs between its cars' night and its lorries'.
#[test]
fn a_roads_period_shares_weigh_its_categories_by_their_vehicles() {
    let tables = SourceTables::test_fixture();
    let de = u16::from_le_bytes(*b"DE");
    let [cars, lorries] = [false, true].map(|heavy| period_shares(tables, de, 3, heavy));
    let shares = [cars, lorries, lorries, cars];
    let mixed = road_period_shares([900.0, 0.0, 100.0, 0.0], &shares);
    assert!(mixed[2] > cars[2] && mixed[2] < lorries[2], "{mixed:?}");
    assert!((mixed.iter().sum::<f64>() - 1.0).abs() < 0.003);
    assert_eq!(
        road_period_shares([0.0; 4], &shares),
        cars.map(|s| (s * 1e3).round() / 1e3)
    );
}

/// A two-way rural road at its country's national limit runs at 0.845 of it (DfT's free-flow
/// speeds); motorways, one-way carriageways, towns, a lower posted limit and slow lanes keep
/// their limit.
#[test]
fn rural_roads_run_below_their_national_limit() {
    let tables = SourceTables::test_fixture();
    assert!(free_flows_below_limit(4, 1, false, 90.0, 90.0));
    assert!(
        !free_flows_below_limit(4, 1, false, 80.0, 100.0),
        "a road signed 80 where the open road allows 100"
    );
    assert!(!free_flows_below_limit(4, 2, false, 90.0, 90.0), "a town");
    // Spain's rural limit is 90 while its primaries are signed 80 at the median: a primary
    // signed 80 is driven at 80, as the national limit is the law's, not the median sign.
    let es = u16::from_le_bytes(*b"ES");
    assert_eq!(default_speed(tables, 2, es, 1), (80.0, "tagged_median"));
    assert!(!free_flows_below_limit(
        2,
        1,
        false,
        80.0,
        f64::from(legal_speed(tables, 2, es, 1))
    ));
    assert!(
        !free_flows_below_limit(0, 1, false, 130.0, 130.0),
        "a motorway"
    );
    assert!(
        !free_flows_below_limit(1, 1, true, 110.0, 110.0),
        "a dual carriageway"
    );
    assert!(
        !free_flows_below_limit(5, 1, false, 50.0, 30.0),
        "a village lane"
    );
    assert!((90.0 * tables.rural_free_flow[0] - 76.05).abs() < 1e-9);
    let fr = u16::from_le_bytes(*b"FR");
    // On an 80 km/h rural single carriageway lorries take their own 0.799 share (63.92 km/h,
    // below cars' 67.60 km/h), while on a 110 km/h motorway they keep their national cap.
    assert!((heavy_speed(tables, 80.0, true, fr) - 63.92).abs() < 1e-9);
    assert!((heavy_speed(tables, 110.0, false, fr) - 90.0).abs() < 1e-9);
    let de = u16::from_le_bytes(*b"DE");
    assert!((heavy_speed(tables, 100.0, true, de) - 79.9).abs() < 1e-9);
}

/// Production path through `road::convert`: a rural two-way single carriageway in France at
/// 80 km/h emits its heavy-vehicle flow at 80 * 0.799 = 63.92 km/h (not 80 or cars' 67.60),
/// while a one-way motorway at 110 km/h caps heavy vehicles at 90 km/h without the rural ratio.
#[test]
fn convert_applies_heavy_rural_free_flow_ratio_on_rural_single_carriageways() {
    use arrow_array::{
        ArrayRef, BooleanArray, Float32Array, Float64Array, Int16Array, Int32Array, Int64Array,
        StringArray, UInt8Array, UInt16Array,
    };
    use arrow_schema::{Field, Schema};
    use std::collections::HashMap;
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let square = Square { x: 256, y: 256 };
    let sq_dir = dir.path().join("prepared/z9/256/256");
    std::fs::create_dir_all(&sq_dir).unwrap();
    let center = 1 << 29;
    let fr = u16::from_le_bytes(*b"FR");
    let columns: Vec<(&str, ArrayRef)> = vec![
        ("osm_id", Arc::new(Int64Array::from(vec![101, 102]))),
        ("segment_idx", Arc::new(Int16Array::from(vec![0, 0]))),
        (
            "start_gx",
            Arc::new(Int32Array::from(vec![center + 1_000, center + 1_000])),
        ),
        (
            "start_gy",
            Arc::new(Int32Array::from(vec![center + 1_000, center + 2_000])),
        ),
        (
            "end_gx",
            Arc::new(Int32Array::from(vec![center + 2_000, center + 2_000])),
        ),
        (
            "end_gy",
            Arc::new(Int32Array::from(vec![center + 1_000, center + 2_000])),
        ),
        ("road_class", Arc::new(UInt8Array::from(vec![3, 0]))),
        ("speed_limit", Arc::new(UInt8Array::from(vec![80, 110]))),
        ("surface_type", Arc::new(UInt8Array::from(vec![0, 0]))),
        ("lanes", Arc::new(UInt8Array::from(vec![2, 2]))),
        ("oneway", Arc::new(UInt8Array::from(vec![0, 1]))),
        ("junction", Arc::new(UInt8Array::from(vec![0, 0]))),
        ("built_up", Arc::new(UInt8Array::from(vec![1, 1]))),
        ("access", Arc::new(UInt8Array::from(vec![0, 0]))),
        ("tunnel", Arc::new(BooleanArray::from(vec![false, false]))),
        ("bridge", Arc::new(BooleanArray::from(vec![false, false]))),
        ("name", Arc::new(StringArray::from(vec!["D1", "A1"]))),
        ("ref", Arc::new(StringArray::from(vec!["D 1", "A 1"]))),
        ("country_iso", Arc::new(UInt16Array::from(vec![fr, fr]))),
        ("length_m", Arc::new(Float32Array::from(vec![100.0, 100.0]))),
        ("source_id", Arc::new(UInt16Array::from(vec![1041, 1041]))),
        ("traffic_estimated", Arc::new(UInt8Array::from(vec![0, 0]))),
        ("aadt_light", Arc::new(Float64Array::from(vec![0.0, 0.0]))),
        ("aadt_medium", Arc::new(Float64Array::from(vec![0.0, 0.0]))),
        (
            "aadt_heavy",
            Arc::new(Float64Array::from(vec![1_000.0, 1_000.0])),
        ),
        ("aadt_moto", Arc::new(Float64Array::from(vec![0.0, 0.0]))),
        (
            "cross_section_aadt",
            Arc::new(Float64Array::from(vec![1_000.0, 1_000.0])),
        ),
        ("way_start_node", Arc::new(Int64Array::from(vec![1, 3]))),
        ("way_end_node", Arc::new(Int64Array::from(vec![2, 4]))),
    ];
    let fields: Vec<Field> = columns
        .iter()
        .map(|(name, array)| Field::new(*name, array.data_type().clone(), false))
        .collect();
    let schema = Arc::new(Schema::new_with_metadata(
        fields,
        HashMap::from([
            ("grid".into(), "z30".into()),
            ("roads_contract".into(), "country_baked_v1".into()),
            ("road_traffic_contract".into(), "1".into()),
        ]),
    ));
    let batch = arrow_array::RecordBatch::try_new(
        schema.clone(),
        columns.into_iter().map(|(_, a)| a).collect(),
    )
    .unwrap();
    let mut writer = arrow_ipc::writer::FileWriter::try_new(
        std::fs::File::create(sq_dir.join("roads.arrow")).unwrap(),
        &schema,
    )
    .unwrap();
    writer.write(&batch).unwrap();
    writer.finish().unwrap();

    // Sea grid: Temperature::at returns REFERENCE_AIR_TEMPERATURE_C (20 C) everywhere.
    let temp_path = dir.path().join("bio1.f32");
    let sea: Vec<u8> = (-3.4e38f32).to_le_bytes().repeat(2_160 * 1_080);
    std::fs::write(&temp_path, sea).unwrap();
    let temperature = Temperature::load(&temp_path).unwrap();
    let dev4 = Dev4 {
        prepared: dir.path().join("prepared"),
        rasters: dir.path().join("rasters"),
    };
    let tables = SourceTables::test_fixture();
    let mut out = Vec::new();
    convert(
        (&dev4, &temperature, None, None, tables),
        square,
        None,
        &Decks::default(),
        &mut out,
    )
    .unwrap();
    assert_eq!(out.len(), 2);

    let expected_day = |class_index: usize, speed_kmh: f64| {
        let share = period_shares(tables, fr, class_index, true)[0];
        let vph = 1_000.0 * share / PERIOD_HOURS[0];
        line_emission_db(
            &[CategoryFlow {
                vehicles_per_hour: vph,
                speed_kmh,
                category: VehicleCategory::Heavy,
                slope_percent: 0.0,
                junction: None,
                // Lorries burn fuel whatever share of the country's cars drives on batteries.
                electric_share: 0.0,
            }],
            (
                &REFERENCE_SURFACE,
                physics::emission::road::REFERENCE_AIR_TEMPERATURE_C,
            ),
        )
    };

    // Row 0 (rural 2-way secondary, 80 km/h): heavy speed = 80 * 0.799 = 63.92 km/h.
    let rural_at_hgv = expected_day(3, 80.0 * 0.799);
    let rural_at_unscaled = expected_day(3, 80.0);
    let rural_at_car = expected_day(3, 80.0 * 0.845);
    for (band, (&actual, &expected)) in out[0].attribute.emission[0]
        .iter()
        .zip(&rural_at_hgv)
        .enumerate()
    {
        assert!(
            (actual - expected).abs() < 1e-9,
            "band {band}: {actual} vs {expected}"
        );
    }
    assert!(
        (out[0].attribute.emission[0][4] - rural_at_unscaled[4]).abs() > 1.0,
        "rural heavy flow must not run at unscaled 80 km/h"
    );
    assert!(
        (out[0].attribute.emission[0][4] - rural_at_car[4]).abs() > 0.2,
        "rural heavy flow must use 0.799, not cars' 0.845"
    );

    // Row 1 (one-way motorway, 110 km/h): heavy speed = FR cap 90 km/h (no rural ratio).
    let motorway_at_cap = expected_day(0, 90.0);
    for (band, (&actual, &expected)) in out[1].attribute.emission[0]
        .iter()
        .zip(&motorway_at_cap)
        .enumerate()
    {
        assert!(
            (actual - expected).abs() < 1e-9,
            "band {band}: {actual} vs {expected}"
        );
    }
}
