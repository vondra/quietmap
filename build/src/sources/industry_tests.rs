//! Industrial rows: power physics, silent classes, facility shares and turbine inputs.

use super::*;

fn row(source_type: u8) -> IndustrialRow {
    IndustrialRow {
        osm_kind: "way".into(),
        osm_id: 1,
        centroid: (1 << 29, 1 << 29),
        source_type,
        site_subtype: 0,
        name: String::new(),
        rated_power_kw: None,
        ring: Vec::new(),
        holes: Vec::new(),
        area_m2: Some(46_710.0),
        nace: None,
        tags: Tags::new(),
        suppressed: false,
        source_id: 0,
    }
}

fn tagged(source_type: u8, tags: &str) -> IndustrialRow {
    IndustrialRow {
        tags: parse_tags(tags),
        ..row(source_type)
    }
}

fn emission(row: &IndustrialRow) -> Option<RowEmission> {
    row_emission(row, &FacilityJoins::default())
}

fn day_dba(row: &IndustrialRow) -> Option<f64> {
    Some(emission(row)?.sound.day_dba)
}

/// Registry solar (NACE 3599) at 24 MW is the Vienna pilot 96.8, untagged solar the area density;
/// substations take their rating, else their class median; the rest of the power classes are silent.
#[test]
fn power_classes_use_their_own_physics_and_outlines_stay_silent() {
    let registry = IndustrialRow {
        nace: Some(SOLAR_NACE),
        ..tagged(0, r#"{}"#)
    };
    let registry = IndustrialRow {
        rated_power_kw: Some(24_000.0),
        ..registry
    };
    assert!((day_dba(&registry).unwrap() - 96.8).abs() < 0.1);
    let untagged = day_dba(&row(SOURCE_SOLAR_FARM)).unwrap();
    assert!((untagged - (88.0 + 10.0 * (4.671 * 0.55f64).log10() - 5.0)).abs() < 1e-9);
    let rated = tagged(SOURCE_SUBSTATION, r#"{"rating":"50 MVA"}"#);
    assert!((day_dba(&rated).unwrap() - substation_sound_power(50.0).day_dba).abs() < 1e-9);
    let auto = tagged(SOURCE_SUBSTATION, r#"{"transformer":"auto"}"#);
    assert!((day_dba(&auto).unwrap() - substation_sound_power(160.0).day_dba).abs() < 1e-9);
    let substation = emission(&rated).unwrap();
    assert_eq!(
        (substation.sound.night_offset_db, substation.height_m),
        (0.0, 5.0)
    );
    for silent in [
        SOURCE_RAIL_YARD,
        SOURCE_WIND_OUTLINE,
        SOURCE_INACTIVE,
        SOURCE_TRANSFORMER,
        16,
        u8::MAX,
    ] {
        assert_eq!(day_dba(&row(silent)), None, "type {silent}");
    }
    assert_eq!(
        day_dba(&IndustrialRow {
            suppressed: true,
            ..row(0)
        }),
        None
    );
    assert_eq!(
        day_dba(&tagged(SOURCE_SUBSTATION, r#"{"substation":"gas"}"#)),
        None
    );
}

/// Ten equal parts of a 100 MVA (or 0.4 MVA) facility radiate what the whole does; a solar plant
/// shares its nameplate, while unit outputs and area densities are already per part.
#[test]
fn facility_parts_share_one_acoustic_power_by_area() {
    for rating in ["100 MVA", "0.4 MVA"] {
        let part = |share: &str| {
            let tags = format!(r#"{{"rating":"{rating}","qm:facility_share":"{share}"}}"#);
            10f64.powf(day_dba(&tagged(SOURCE_SUBSTATION, &tags)).unwrap() / 10.0)
        };
        let error_db = 10.0 * (10.0 * part("0.1") / part("1")).log10();
        assert!(error_db.abs() < 0.15, "{rating}: {error_db:+.2} dB");
    }
    let solar = |tags: &str, kw: Option<f64>| {
        let row = IndustrialRow {
            rated_power_kw: kw,
            ..tagged(SOURCE_SOLAR_FARM, tags)
        };
        10f64.powf(day_dba(&row).unwrap() / 10.0)
    };
    let nameplate = r#"{"plant:output:electricity":"24 MW","qm:facility_share":"0.5"}"#;
    let whole = r#"{"plant:output:electricity":"24 MW"}"#;
    assert!((10.0 * (2.0 * solar(nameplate, None) / solar(whole, None)).log10()).abs() < 0.15);
    let half = r#"{"qm:facility_share":"0.5"}"#;
    assert_eq!(solar(half, None), solar("{}", None));
    assert_eq!(solar(half, Some(5.0)), solar("{}", Some(5.0)));
}

#[test]
fn solar_points_need_an_output_or_a_footprint_and_generators_defer_to_their_plant() {
    let bare = IndustrialRow {
        area_m2: None,
        ..row(SOURCE_SOLAR_FARM)
    };
    assert_eq!(day_dba(&bare), None);
    let unit = IndustrialRow {
        rated_power_kw: Some(5.0),
        ..bare
    };
    assert!((day_dba(&unit).unwrap() - (88.0 + 10.0 * 0.005f64.log10() - 5.0)).abs() < 1e-9);
    let (x, y) = (1 << 29, 1 << 29);
    let plant_ring = vec![
        (x - 500, y - 500),
        (x + 500, y - 500),
        (x + 500, y + 500),
        (x - 500, y + 500),
    ];
    let mut joins = FacilityJoins::default();
    joins.add_row(
        SOURCE_SOLAR_FARM,
        ("way", 2),
        (x, y),
        &plant_ring,
        &parse_tags(r#"{"power":"plant"}"#),
    );
    let generator = tagged(SOURCE_SOLAR_FARM, r#"{"power":"generator"}"#);
    assert_eq!(row_emission(&generator, &joins), None);
    let plant = IndustrialRow {
        ring: plant_ring,
        ..tagged(SOURCE_SOLAR_FARM, r#"{"power":"plant"}"#)
    };
    assert!(row_emission(&plant, &joins).is_some());
}

#[test]
fn profiles_resolve_nace_then_subtype_then_type_with_their_heights() {
    let steel = IndustrialRow {
        nace: Some(2410),
        area_m2: Some(3_000_000.0),
        ..row(0)
    };
    let expected = area_law_sound_power(
        &nace_profile(2410).unwrap(),
        3e6,
        INDUSTRIAL_AREA_CAP_HEAVY_M2,
    );
    assert_eq!(
        row_emission(&steel, &FacilityJoins::default()),
        Some(RowEmission {
            sound: expected,
            height_m: 10.0,
            label: "industrial_area",
            area_m2: 3e6,
            land_only: true,
        })
    );
    let warehouse = IndustrialRow {
        site_subtype: 1,
        area_m2: Some(10_000.0),
        ..row(3)
    };
    assert!(
        (day_dba(&warehouse).unwrap() - 86.0 - a_weighted_sum(&nace_profile(5210).unwrap())).abs()
            < 1e-9
    );
    let quarry = emission(&row(SOURCE_QUARRY)).unwrap();
    assert_eq!((quarry.height_m, quarry.label), (8.0, "quarry"));
}

fn a_weighted_sum(profile: &IndustrialProfile) -> f64 {
    physics::emission::spectrum::a_weighted_level_db(&profile.spectrum_db)
}

/// A site's points inside a building take it as their own: a 200 m square factory whose west half is
/// one hall gives the hall's id to the points standing in it and none to the others.
#[test]
fn a_site_point_inside_a_building_takes_it_as_its_own() {
    let (x, y) = (1 << 29, 1 << 29);
    // 200 m of the equator in z30 cells.
    let side = (200.0 / crate::dev4::Z30_QUANTUM_M) as i32;
    let square = |x0: i32, x1: i32| vec![(x0, y), (x1, y), (x1, y + side), (x0, y + side)];
    let site = IndustrialRow {
        centroid: (x + side / 2, y + side / 2),
        ring: square(x, x + side),
        area_m2: None,
        ..row(3)
    };
    let mut hall = RingIndex::default();
    hall.add(42, vec![vec![square(x, x + side / 2)]]);
    let mut out = Vec::new();
    let dry = |_, _| Ok(0.0);
    place(&site, &emission(&site).unwrap(), &hall, dry, &mut out).unwrap();
    let inside = out
        .iter()
        .filter(|piece| piece.attribute.footprint_id == 42)
        .count();
    let outside = out
        .iter()
        .filter(|piece| piece.attribute.footprint_id == 0)
        .count();
    assert!(
        inside > 0 && outside > 0,
        "{inside} inside, {outside} outside of {}",
        out.len()
    );
    assert_eq!(inside + outside, out.len());
}

/// A 600 m square port whose west half is open water and whose next 150 m are half water: it emits
/// from its land alone, each point its cell's land, and shows that power; a site on water alone
/// emits nothing. A quarry, a mine, a sewage works by its tag or its register, a shipyard and a
/// solar farm work on their water, and a site that emits from a single point emits wherever it is.
#[test]
fn an_industrial_site_emits_from_its_land() {
    let (x, y) = (1 << 29, 1 << 29);
    let side = (600.0 / crate::dev4::Z30_QUANTUM_M) as i32;
    let site = |source_type, area_m2| IndustrialRow {
        centroid: (x + side / 2, y + side / 2),
        ring: vec![(x, y), (x + side, y), (x + side, y + side), (x, y + side)],
        area_m2,
        ..row(source_type)
    };
    let place_on = |site: &IndustrialRow, water: &dyn Fn(f64) -> f64| {
        let mut out = Vec::new();
        let water = |_, lon| Ok(water(lon));
        let emission = emission(site).unwrap();
        place(site, &emission, &RingIndex::default(), water, &mut out).unwrap();
        out
    };
    let energy = |site: &IndustrialRow, water: &dyn Fn(f64) -> f64| {
        (place_on(site, water).iter())
            .map(|piece| 10f64.powf(piece.attribute.emission[0][4] / 10.0))
            .sum::<f64>()
    };
    let metres_east = |lon: f64| (lon - z30_corner_degrees(x, y).1) * 111_320.0;
    let west = |lon: f64| match metres_east(lon) {
        east if east < 300.0 => 1.0,
        east if east < 450.0 => 0.5,
        _ => 0.0,
    };
    let share = |site: &IndustrialRow| energy(site, &west) / energy(site, &|_| 0.0);
    for area_site in [site(0, None), site(3, None), site(0, Some(50_000.0))] {
        let land = share(&area_site);
        assert!((land - 0.375).abs() < 0.07, "{land}");
        let shown = place_on(&area_site, &west)[0].attribute.display[7]
            .as_f64()
            .unwrap();
        let whole = emission(&area_site).unwrap().sound.day_dba;
        assert!(
            (shown - whole - 10.0 * land.log10()).abs() < 0.06,
            "{shown} {whole}"
        );
        assert_eq!(energy(&area_site, &|_| 1.0), 0.0);
    }
    let on_water = [
        site(SOURCE_QUARRY, None),
        site(SOURCE_WASTEWATER, None),
        IndustrialRow {
            site_subtype: SUBTYPE_MINE,
            ..site(0, None)
        },
        IndustrialRow {
            nace: Some(3700),
            ..site(0, None)
        },
        IndustrialRow {
            site_subtype: SUBTYPE_PORT,
            tags: parse_tags(r#"{"industrial":"shipyard"}"#),
            ..site(0, None)
        },
        site(SOURCE_SOLAR_FARM, None),
    ];
    for works in on_water {
        assert_eq!(share(&works), 1.0, "{}", works.source_type);
    }
    let port = IndustrialRow {
        site_subtype: SUBTYPE_PORT,
        tags: parse_tags(r#"{"industrial":"port"}"#),
        ..site(0, None)
    };
    assert!(share(&port) < 0.5);
    let small = site(0, Some(4_000.0));
    assert_eq!(energy(&small, &|_| 1.0), energy(&small, &|_| 0.0));
}

#[test]
fn retired_industrial_wind_parameters_cannot_change_the_independent_turbine_emission() {
    for source_type in [SOURCE_WIND_TURBINE, SOURCE_WIND_OUTLINE] {
        for rated_power_kw in [None, Some(600.0), Some(6000.0)] {
            assert_eq!(
                emission(&IndustrialRow {
                    rated_power_kw,
                    ..row(source_type)
                }),
                None
            );
        }
    }
}

#[test]
fn a_military_site_has_no_area_law_and_does_not_suppress_residential_buildings() {
    let (x, y) = (1 << 29, 1 << 29);
    let ring = vec![
        (x - 1_000, y - 1_000),
        (x + 1_000, y - 1_000),
        (x + 1_000, y + 1_000),
        (x - 1_000, y + 1_000),
    ];
    let range = IndustrialRow {
        ring: ring.clone(),
        ..tagged(
            SOURCE_MILITARY_RANGE,
            r#"{"landuse":"military","military":"training_area"}"#,
        )
    };
    assert_eq!(emission(&range), None);
    let outlines = site_outlines_from_rows(vec![range]);
    assert_eq!(outlines.containing((x, y)), None);

    let factory = IndustrialRow { ring, ..row(3) };
    let factory_outlines = site_outlines_from_rows(vec![factory]);
    assert!(factory_outlines.containing((x, y)).is_some());
}
