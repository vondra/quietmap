//! Publisher conversion preserves identity, units, dates and inactive evidence before matching.

use super::*;
use crate::facilities::model::StatusRule;

fn regions() -> Regions {
    let temporary = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(temporary.path(),r#"{"regions":[{"country":"XY","continent":1,"disputed":false,"polygons":[[[[-2,-2],[2,-2],[2,2],[-2,2],[-2,-2]]]]}]}"#).unwrap();
    Regions::read(temporary.path()).unwrap()
}
fn input() -> crate::year::Input {
    serde_json::from_value(json!({"id":"register","kind":"prepare-industrial-sites","region":"world","publisher":"test","url":"https://example.org","observed":{"start":"2000","end":"2000"},"published":null,"licence":"CC0","public_ok":true,"depends_on":[],"description":"test"})).unwrap()
}

#[test]
fn publisher_identity_units_and_status_survive_record_order_and_unknown_dates() {
    let spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 3511,
        identities: vec!["publisher_id".into()],
        names: vec!["Name".into()],
        capacity_fields: vec!["MW".into()],
        capacity_unit: "kW".into(),
        capacity_scale: 1000.0,
        start_fields: vec!["opened".into()],
        status: Some(StatusRule {
            fields: vec!["Status".into()],
            pattern: "^operating$".into(),
            operating_pattern: "^operating$".into(),
            inactive_pattern: "^(retired|mothballed)$".into(),
            blank: false,
        }),
        ..Default::default()
    };
    let raw = vec![
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"publisher_id":"A","Name":"Quoted, plant","MW":"2.5 MW","opened":"1998","Status":"Operating"}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[1,1]},"properties":{"publisher_id":"B","MW":"","opened":"unknown","Status":"retired"}}),
    ];
    let converted = normalize(
        &spec,
        &input(),
        raw.clone(),
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert_eq!(converted[0].identity, "register/A");
    assert_eq!(converted[0].capacity, Some(2500.0));
    assert_eq!(converted[0].operating_from.as_deref(), Some("1998"));
    assert_eq!(converted[1].capacity, None);
    assert_eq!(converted[1].operating_from, None);
    assert_eq!(converted[1].operating_state, 2);
    let reversed = normalize(
        &spec,
        &input(),
        raw.into_iter().rev().collect(),
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert_eq!(converted[0].identity, reversed[1].identity);
    assert_eq!(
        converted[0].evidence_identity,
        reversed[1].evidence_identity
    );
}

#[test]
fn planned_retirement_does_not_close_an_operating_unit_and_admission_does_not_claim_operation() {
    assert_eq!(dates::dated_history("2916-09-24", "2000-01-01"), None);
    assert_eq!(dates::dated_history("2001", "2000-01-01"), None);
    assert_eq!(
        dates::dated_history("1999", "2000-01-01").as_deref(),
        Some("1999")
    );
    let mut spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 3511,
        end_fields: vec!["Retired_year".into()],
        status: Some(StatusRule {
            fields: vec!["Status".into()],
            pattern: "operating|construction".into(),
            operating_pattern: "^operating$".into(),
            inactive_pattern: "^retired$".into(),
            blank: true,
        }),
        ..Default::default()
    };
    let raw: Vec<_> = ["operating", "retired", "construction", ""].into_iter().map(|status|
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"Status":status,"Retired_year":"1999"}})).collect();
    let rows = normalize(
        &spec,
        &input(),
        raw.clone(),
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert_eq!(
        rows.iter().map(|r| r.operating_state).collect::<Vec<_>>(),
        [1, 2, 0, 0]
    );
    assert_eq!(
        rows.iter()
            .map(|r| r.classification_admitted)
            .collect::<Vec<_>>(),
        [1, 0, 1, 1]
    );
    assert_eq!(rows[0].operating_until, None);
    assert_eq!(rows[1].operating_until.as_deref(), Some("1999"));
    assert_eq!(rows[2].operating_until, None);
    assert_ne!(rows[0].evidence_identity, rows[1].evidence_identity);
    spec.status = None;
    let rows = normalize(
        &spec,
        &input(),
        raw,
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert!(
        rows.iter()
            .all(|r| r.operating_state == 0 && r.classification_admitted == 1)
    );
}

#[test]
fn a_concession_can_cover_owned_land_while_its_centroid_lies_outside_the_scope() {
    let spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 700,
        containment: true,
        scope: Some(crate::facilities::model::Scope {
            bbox: [-1.0, -1.0, 1.0, 1.0],
            ..Default::default()
        }),
        geometry_types: vec!["Polygon".into()],
        ..Default::default()
    };
    let raw = vec![
        json!({"type":"Feature","geometry":{"type":"Polygon","coordinates":[[[0,0],[6,0],[6,1],[0,1],[0,0]]]},"properties":{}}),
    ];
    let rows = normalize(
        &spec,
        &input(),
        raw,
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].role, REGISTRY_AREA);
    assert!(rows[0].longitude > 1.0);
}

#[test]
fn csv_quotes_and_annex_subactivities_preserve_publisher_meaning() {
    let temporary = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        temporary.path(),
        "latitude,longitude,primary_fuel,name\n0,1,Gas,\"Works, west\"\n",
    )
    .unwrap();
    let raw = features(temporary.path(), "gppd-csv").unwrap();
    assert_eq!(raw[0]["name"], "Works, west");
    assert_eq!(classify::activity("gppd", &raw[0], 0).unwrap(), 3511);
    for (activity, expected) in [
        ("2(c)(ii) — forging", 2550),
        ("2(e)(i)", 2442),
        ("3(a)", 810),
        ("not reported", 0),
    ] {
        assert_eq!(
            classify::activity("annex", &json!({"EPRTRAnnexIMainActivity":activity}), 0).unwrap(),
            expected
        );
    }
}

#[test]
fn a_capacity_weighted_commissioning_year_cannot_date_a_plant_opening() {
    let spec = InputSpec {
        input: "register".into(),
        format: "gppd-csv".into(),
        classifier: "gppd".into(),
        start_fields: vec!["commissioning_year".into()],
        ..Default::default()
    };
    let raw = vec![
        json!({"latitude":"0", "longitude":"0", "primary_fuel":"Gas", "commissioning_year":"1990"}),
    ];
    let rows = normalize(
        &spec,
        &input(),
        raw,
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].activity, 3511);
    assert_eq!(rows[0].operating_from, None);
    assert_eq!(rows[0].operating_state, 0);
}

#[test]
fn proposed_commissioning_is_not_an_operating_interval_or_a_factory_closure() {
    let spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 3599,
        start_fields: vec!["start".into()],
        status: Some(StatusRule {
            fields: vec!["status".into()],
            pattern: "^operating$".into(),
            operating_pattern: "^operating$".into(),
            inactive_pattern: "^(retired|mothballed)$".into(),
            blank: false,
        }),
        ..Default::default()
    };
    let raw = vec![
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"start":"2001","status":"construction"}}),
    ];
    let rows = normalize(
        &spec,
        &input(),
        raw,
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert_eq!(rows[0].operating_state, 0);
    assert_eq!(rows[0].operating_from, None);
}

#[test]
fn written_generation_types_preserve_known_fuels_without_guessing_a_hybrid_mix() {
    for (kind, expected) in [
        ("Termoelectrica Diesel o Gas Oil", 3511),
        ("Termoelectrica Gas Natural", 3511),
        ("Solar Fotovotaica", 3599),
        ("Micro Central Hidroelectrica", 3512),
        ("Solar Hibrido", 0),
    ] {
        assert_eq!(
            classify::activity("generation-type", &json!({"Tipo":kind}), 0).unwrap(),
            expected
        );
    }
}

#[test]
fn numeric_voltage_strings_obey_the_threshold_while_missing_values_remain_unknown() {
    let raw: Vec<_> = [json!(0), json!("0"), json!(66), json!("66"), json!(110), json!(null)]
        .into_iter()
        .map(|voltage| json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"voltage":voltage}}))
        .collect();
    let mut spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 3511,
        minimum_voltage: Some(110.0),
        voltage_fields: vec!["voltage".into()],
        ..Default::default()
    };
    assert_eq!(
        normalize(
            &spec,
            &input(),
            raw.clone(),
            &regions(),
            &mut HashSet::new(),
            "2001-01-01",
        )
        .unwrap()
        .len(),
        2
    );
    spec.voltage_positive_only = true;
    assert_eq!(
        normalize(
            &spec,
            &input(),
            raw,
            &regions(),
            &mut HashSet::new(),
            "2001-01-01",
        )
        .unwrap()
        .len(),
        4
    );
}

#[test]
fn publisher_fuel_precedence_and_literal_status_remain_distinct() {
    let properties = json!({"Type":"solar hydro"});
    assert_eq!(
        classify::activity("gem-fuel", &properties, 0).unwrap(),
        3599
    );
    assert_eq!(
        classify::activity("explicit-fuel", &properties, 0).unwrap(),
        3512
    );
    let spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 500,
        status: Some(StatusRule {
            fields: vec!["status".into()],
            pattern: "(?-i:^Operating$)".into(),
            operating_pattern: "(?-i:^Operating$)".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let raw = ["Operating", "operating"].into_iter().map(|status| json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"status":status}})).collect();
    let rows = normalize(
        &spec,
        &input(),
        raw,
        &regions(),
        &mut HashSet::new(),
        "2001-01-01",
    )
    .unwrap();
    assert_eq!((rows[0].operating_state, rows[1].operating_state), (1, 0));
}

#[test]
fn post_cutoff_blank_status_and_deduplicated_units_cannot_leak_or_shadow_earlier_plants() {
    let mut later_input = input();
    later_input.observed = serde_json::from_value(json!({"start":"2026","end":"2026"})).unwrap();
    // 1. Blank-status admitted row with a 2025 commissioning date is excluded at as_of 2025-01-01,
    // while a blank-status row opened in 2022 survives with its opening date preserved.
    let blank_spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 3511,
        identities: vec!["id".into()],
        start_fields: vec!["opened".into()],
        status: Some(StatusRule {
            fields: vec!["status".into()],
            pattern: "^operating$".into(),
            operating_pattern: "^operating$".into(),
            inactive_pattern: "^retired$".into(),
            blank: true,
        }),
        ..Default::default()
    };
    let blank_raw = vec![
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"id":"future","status":"","opened":"2025"}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.1,0.1]},"properties":{"id":"existing","status":"","opened":"2022"}}),
    ];
    let blank_rows = normalize(
        &blank_spec,
        &later_input,
        blank_raw,
        &regions(),
        &mut HashSet::new(),
        "2025-01-01",
    )
    .unwrap();
    assert_eq!(blank_rows.len(), 1);
    assert_eq!(blank_rows[0].identity, "register/existing");
    assert_eq!(blank_rows[0].operating_from.as_deref(), Some("2022"));

    // 2. A 2025 unit encountered first at a deduplicated coordinate cannot steal the slot from a colocated 2010 unit.
    let dedup_spec = InputSpec {
        input: "register".into(),
        format: "geojson".into(),
        classifier: "constant".into(),
        activity: 3511,
        identities: vec!["id".into()],
        start_fields: vec!["opened".into()],
        deduplicate_digits: Some(4),
        ..Default::default()
    };
    let dedup_raw = vec![
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.5,0.5]},"properties":{"id":"new2025","opened":"2025-03-01"}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.5,0.5]},"properties":{"id":"old2010","opened":"2010-06-01"}}),
    ];
    let dedup_rows = normalize(
        &dedup_spec,
        &later_input,
        dedup_raw,
        &regions(),
        &mut HashSet::new(),
        "2025-01-01",
    )
    .unwrap();
    assert_eq!(dedup_rows.len(), 1);
    assert_eq!(dedup_rows[0].identity, "register/old2010");
}

#[test]
fn us_registers_classify_and_normalize_echo_msha_and_eia_with_scope_status_and_dates() {
    // EPA ECHO NAICS: asphalt -> 2399 (not refinery), refinery -> 1920, lubricants -> 1920,
    // coke -> 1910, sewage only -> 3700 (water/steam -> 0); services, schools, hospitals and
    // public bodies say nothing of the site (0), even beside an ancillary waste permit, and
    // manufacturing beats R&D.
    for (codes, expected) in [
        ("324121", 2399),
        ("324110 325180 424710", 1920),
        ("324191", 1920),
        ("324199", 1910),
        ("221320", 3700),
        ("221310", 0),
        ("221330", 0),
        ("928110", 0),
        ("924110", 0),
        ("488119 562213 622110", 0),
        ("541380 541715 562211 928110", 0),
        ("445110 541713 541714 541715 999999", 0),
        ("541511", 0),
        ("541715 562211", 0),
        ("611310 562211", 0),
        ("621111 562211", 0),
        ("541940 562211", 0),
        ("924110 562212", 3821),
        ("562212", 3821),
        ("336110 541715", 2910),
    ] {
        assert_eq!(
            classify::activity("naics", &json!({"NAICS": codes}), 0).unwrap(),
            expected,
            "NAICS {codes}"
        );
    }

    // MSHA mines: coal, metal and quarry SIC with dated abandonment and scope filtering.
    let xy_scope = crate::facilities::model::Scope {
        countries: vec![u16::from_le_bytes(*b"XY")],
        bbox: [-2.0, -2.0, 2.0, 2.0],
        source_land: true,
        ..Default::default()
    };
    let msha_spec = InputSpec {
        input: "us-msha-mines".into(),
        format: "geojson".into(),
        classifier: "msha-sic".into(),
        scope: Some(xy_scope.clone()),
        identities: vec!["MINE_ID".into()],
        names: vec!["CURRENT_MINE_NAME".into()],
        end_fields: vec!["Retired_date".into()],
        status: Some(StatusRule {
            fields: vec!["Status".into()],
            pattern: "^operating$".into(),
            operating_pattern: "^operating$".into(),
            inactive_pattern: "^retired$".into(),
            blank: false,
        }),
        ..Default::default()
    };
    let mut msha_input = input();
    msha_input.observed =
        serde_json::from_value(json!({"start":"2026-11-27","end":"2026-11-27"})).unwrap();
    let msha_raw = vec![
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"MINE_ID":"0405189","CURRENT_MINE_NAME":"Inland Rock Plant","COAL_METAL_IND":"M","PRIMARY_SIC_CD":"144200","Status":"retired","Retired_date":"2012-03-02"}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.1,0.1]},"properties":{"MINE_ID":"0200024","CURRENT_MINE_NAME":"Morenci","COAL_METAL_IND":"M","PRIMARY_SIC_CD":"102100","Status":"operating","Retired_date":""}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.2,0.2]},"properties":{"MINE_ID":"4800977","CURRENT_MINE_NAME":"Black Thunder","COAL_METAL_IND":"C","PRIMARY_SIC_CD":"122100","Status":"operating","Retired_date":""}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[-11.2,11.2]},"properties":{"MINE_ID":"9999999","CURRENT_MINE_NAME":"Foreign Stub","COAL_METAL_IND":"C","PRIMARY_SIC_CD":"122100","Status":"operating","Retired_date":""}}),
    ];
    let msha_rows = normalize(
        &msha_spec,
        &msha_input,
        msha_raw,
        &regions(),
        &mut HashSet::new(),
        "2025-01-01",
    )
    .unwrap();
    assert_eq!(msha_rows.len(), 3, "foreign point outside scope dropped");
    assert_eq!(
        (
            msha_rows[0].activity,
            msha_rows[0].operating_state,
            msha_rows[0].operating_until.as_deref()
        ),
        (810, 2, Some("2012-03-02"))
    );
    assert_eq!(
        (msha_rows[1].activity, msha_rows[1].operating_state),
        (700, 1)
    );
    assert_eq!(
        (msha_rows[2].activity, msha_rows[2].operating_state),
        (510, 1)
    );

    // EIA-860 generators: normalize with operating/out_of_service/retired status, years & fuels.
    for (tech, expected) in [
        ("Petroleum Liquids", 3511),
        ("Municipal Solid Waste", 3511),
        ("Nuclear", 3511),
        ("Solar Thermal with Energy Storage", 3511),
        ("Geothermal", 3512),
        ("Conventional Hydroelectric", 3512),
        ("Solar Photovoltaic", 3599),
        ("Landfill Gas", 0),
        ("Batteries", 0),
        ("Onshore Wind Turbine", 0),
    ] {
        assert_eq!(
            classify::activity("eia-technology", &json!({"Technology": tech}), 0).unwrap(),
            expected,
            "{tech}"
        );
    }
    let eia_spec = InputSpec {
        input: "us-eia-860-generators".into(),
        format: "geojson".into(),
        classifier: "eia-technology".into(),
        scope: Some(xy_scope),
        identities: vec!["Unit_ID".into()],
        names: vec!["Plant_Name".into()],
        capacity_fields: vec!["Capacity_MW".into()],
        capacity_unit: "kW".into(),
        capacity_scale: 1000.0,
        start_fields: vec!["Operating_Year".into()],
        end_fields: vec!["Retirement_Year".into()],
        status: Some(StatusRule {
            fields: vec!["Status".into()],
            pattern: "^operating$".into(),
            operating_pattern: "^operating$".into(),
            inactive_pattern: "^retired$".into(),
            blank: false,
        }),
        ..Default::default()
    };
    let mut eia_input = input();
    eia_input.observed =
        serde_json::from_value(json!({"start":"2025-12-31","end":"2025-12-31"})).unwrap();
    let eia_raw = vec![
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{"Unit_ID":"1-1","Plant_Name":"Active Plant","Technology":"Nuclear","Capacity_MW":"1100","Status":"operating","Operating_Year":"1985","Retirement_Year":""}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.1,0.1]},"properties":{"Unit_ID":"1-SB","Plant_Name":"Standby Diesel","Technology":"Petroleum Liquids","Capacity_MW":"5","Status":"out_of_service","Operating_Year":"1990","Retirement_Year":""}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.2,0.2]},"properties":{"Unit_ID":"2-1","Plant_Name":"Retired Coal","Technology":"Conventional Steam Coal","Capacity_MW":"500","Status":"retired","Operating_Year":"1975","Retirement_Year":"2025"}}),
        json!({"type":"Feature","geometry":{"type":"Point","coordinates":[0.3,0.3]},"properties":{"Unit_ID":"3-1","Plant_Name":"Future Solar","Technology":"Solar Photovoltaic","Capacity_MW":"100","Status":"operating","Operating_Year":"2025","Retirement_Year":""}}),
    ];
    let eia_rows = normalize(
        &eia_spec,
        &eia_input,
        eia_raw,
        &regions(),
        &mut HashSet::new(),
        "2025-01-01",
    )
    .unwrap();
    assert_eq!(
        eia_rows.len(),
        3,
        "2025 opening skipped at 2025-01-01 cutoff"
    );
    assert_eq!(
        (
            eia_rows[0].operating_state,
            eia_rows[0].classification_admitted
        ),
        (1, 1)
    );
    assert_eq!(
        (
            eia_rows[1].operating_state,
            eia_rows[1].classification_admitted
        ),
        (0, 0),
        "standby unit is neither operating nor admitted"
    );
    assert_eq!(
        (
            eia_rows[2].operating_state,
            eia_rows[2].operating_until.as_deref()
        ),
        (2, Some("2025"))
    );
}
