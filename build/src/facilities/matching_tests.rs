//! Regression cases for containing ownership, register precedence and historical admission.

use super::{
    geometry, matching,
    model::{InputSpec, Model, NameRule},
    records::{Facility, INDUSTRY, REGISTRY_AREA, REGISTRY_POINT},
};
use geos::{Geom, Geometry};
use std::collections::BTreeMap;

fn name_rule(keywords: &[&str], activity: u16) -> NameRule {
    NameRule {
        keywords: keywords.iter().map(|s| (*s).into()).collect(),
        activity,
        source_id: 9000,
        authority_rank: 2,
        authority_edition: 2025,
        bbox: None,
        excluded_countries: vec![],
    }
}

fn model() -> Model {
    Model {
        inputs: vec![InputSpec {
            input: "register".into(),
            ..Default::default()
        }],
        names: vec![
            name_rule(&["solar", "photovoltaic"], 3599),
            name_rule(
                &[
                    "power station",
                    "power plant",
                    "generating station",
                    "kraftwerk",
                    "elektrociepłownia",
                    "发电厂",
                ],
                3511,
            ),
            name_rule(&["mine", "quarry"], 700),
            name_rule(&["chemical", "chemie", "chempark", "raffinerie"], 2000),
            name_rule(&["steel", "stahl", "huta"], 2400),
        ],
        activity_order: BTreeMap::from([
            (500, 103.9),
            (700, 103.9),
            (800, 103.9),
            (1700, 99.4),
            (2000, 99.6),
            (2400, 106.4),
            (2800, 95.6),
            (3500, 102.7),
            (6200, 65.4),
        ]),
        coal_sources: vec![333, 343],
        subtype_divisions: BTreeMap::from([
            (1, vec![46, 47, 52]),
            (
                2,
                vec![
                    5, 6, 7, 8, 10, 11, 13, 14, 15, 16, 17, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28,
                    29, 30, 31, 32, 33, 37, 38, 52,
                ],
            ),
            (3, vec![5, 7, 8]),
            (6, vec![24]),
            (9, vec![37, 38]),
            (12, vec![10, 30, 46, 52]),
            (13, vec![35]),
        ]),
        source_divisions: BTreeMap::from([(4, vec![37])]),
        overlap_minimum_m2: 100_000.0,
        overlap_area_ratio: 2.5,
        estate_min_area_m2: 250_000.0,
        estate_unnamed_area_m2: 1_000_000.0,
        estate_cluster_min_points: 3,
        estate_keywords: vec![
            "zona franca".into(),
            "industrial park".into(),
            "industrial centre".into(),
            "industriepark".into(),
            "port of".into(),
        ],
    }
}
fn area(half_width: f64, source_type: u8) -> Facility {
    let h = half_width;
    let wkt = format!(
        "POLYGON (({} {},{} {},{} {},{} {},{} {}))",
        -h, -h, h, -h, h, h, -h, h, -h, -h
    );
    Facility {
        identity: format!("site/{h}"),
        role: INDUSTRY,
        geometry: Some(Geometry::new_from_wkt(&wkt).unwrap().to_wkb().unwrap()),
        area_m2: Some((h * h * 1e8) as f32),
        source_type,
        source: "osm".into(),
        ..Default::default()
    }
}
fn observation(activity: u16) -> Facility {
    Facility {
        identity: "register/site".into(),
        evidence_identity: "register/site".into(),
        source: "register".into(),
        role: REGISTRY_POINT,
        activity,
        source_id: 10,
        authority_rank: 4,
        classification: 1,
        classification_admitted: 1,
        observed_on: "2001-01-01".into(),
        operating_state: 1,
        ..Default::default()
    }
}
fn classify(sites: &mut [Facility], observations: &[Facility]) {
    matching::classify(sites, observations, &model(), "2002-01-01").unwrap();
}

#[test]
fn a_dedicated_or_quiet_tenant_blocks_fallthrough_to_its_industrial_zone() {
    for (source_type, subtype) in [(12, 0), (0, 1), (4, 0)] {
        let mut tenant = area(0.01, source_type);
        tenant.site_subtype = subtype;
        let mut sites = vec![area(0.1, 0), tenant];
        classify(&mut sites, &[observation(3511)]);
        assert!(sites.iter().all(|s| s.activity == 0));
    }
    let mut sites = vec![area(0.1, 0), area(0.01, 0)];
    classify(&mut sites, &[observation(3511)]);
    assert_eq!((sites[0].activity, sites[1].activity), (0, 3511));
    assert_eq!(sites[1].evidence_identity, "register/site");
}

#[test]
fn first_containing_national_area_follows_points_without_overriding_stronger_evidence() {
    let mut concession = area(0.2, 0);
    let evidence = observation(700);
    concession.activity = evidence.activity;
    concession.source = evidence.source.clone();
    concession.source_id = evidence.source_id;
    concession.authority_rank = 4;
    concession.classification = 1;
    concession.classification_admitted = 1;
    concession.operating_state = 1;
    concession.observed_on = evidence.observed_on;
    concession.role = REGISTRY_AREA;
    for (rank, expected) in [(4, 700), (5, 3511)] {
        let mut point = observation(3511);
        point.authority_rank = rank;
        point.source_id = if rank == 5 { 20 } else { 10 };
        let mut sites = vec![area(0.01, 0)];
        classify(&mut sites, &[point, concession.clone()]);
        assert_eq!(sites[0].activity, expected);
    }
}

#[test]
fn outside_intervals_do_not_classify_or_silence_while_undated_later_registers_classify_with_unknown_operation()
 {
    // Future opening is skipped before matching: neither classifies nor silences an existing tenant.
    let mut future_open = observation(2410);
    future_open.observed_on = "2003-01-01".into();
    future_open.operating_from = Some("2003-01-01".into());
    let mut sites = vec![area(0.01, 0)];
    classify(&mut sites, &[future_open.clone()]);
    assert_eq!((sites[0].activity, sites[0].operating_state), (0, 0));
    let mut earlier_tenant = observation(3511);
    earlier_tenant.identity = "register/earlier".into();
    earlier_tenant.evidence_identity = "register/earlier".into();
    let mut sites = vec![area(0.01, 0)];
    classify(&mut sites, &[earlier_tenant, future_open]);
    assert_eq!((sites[0].activity, sites[0].operating_state), (3511, 1));

    // Pre-cutoff closure does not classify and marks the site inactive.
    let mut closed_before = observation(3511);
    closed_before.operating_until = Some("2001-12-01".into());
    let mut sites = vec![area(0.01, 0)];
    classify(&mut sites, &[closed_before]);
    assert_eq!((sites[0].activity, sites[0].operating_state), (0, 2));

    // Undated later active or blank register classifies the mapped footprint, keeping operation unknown.
    for state in [0_u8, 1] {
        let mut undated = observation(3511);
        undated.observed_on = "2003-01-01".into();
        undated.operating_state = state;
        let mut sites = vec![area(0.01, 0)];
        classify(&mut sites, &[undated]);
        assert_eq!((sites[0].activity, sites[0].operating_state), (3511, 0));
    }

    // Undated later retired record neither classifies nor silences the earlier footprint.
    let mut undated_retired = observation(3511);
    undated_retired.observed_on = "2003-01-01".into();
    undated_retired.operating_state = 2;
    let mut sites = vec![area(0.01, 0)];
    classify(&mut sites, &[undated_retired]);
    assert_eq!((sites[0].activity, sites[0].operating_state), (0, 0));

    // Post-cutoff closure establishes operation at cutoff and classifies even when the later snapshot
    // excluded retired rows from classification_admitted.
    let mut closed_after = observation(3511);
    closed_after.observed_on = "2003-06-01".into();
    closed_after.operating_until = Some("2002-06-01".into());
    closed_after.operating_state = 2;
    closed_after.classification_admitted = 0;
    let mut sites = vec![area(0.01, 0)];
    classify(&mut sites, &[closed_after]);
    assert_eq!((sites[0].activity, sites[0].operating_state), (3511, 1));
}

#[test]
fn adjacent_disjoint_sites_cannot_suppress_one_another() {
    let a = area(0.1, 0);
    let mut b = a.clone();
    b.longitude = 0.3;
    let parts = geometry::rings(b.geometry.as_deref().unwrap()).unwrap();
    let points: Vec<_> = parts[0][0]
        .iter()
        .map(|p| format!("{} {}", p[0] + 0.3, p[1]))
        .collect();
    b.geometry = Some(
        Geometry::new_from_wkt(&format!("POLYGON (({}))", points.join(",")))
            .unwrap()
            .to_wkb()
            .unwrap(),
    );
    let mut second = observation(2410);
    second.longitude = 0.3;
    let mut sites = vec![a, b];
    classify(&mut sites, &[observation(3511), second]);
    assert!(sites.iter().all(|s| s.activity > 0 && s.suppressed == 0));
}

#[test]
fn a_retired_site_is_silent_but_an_operating_unit_keeps_its_shared_site_open() {
    let mut retired = observation(3511);
    retired.operating_state = 2;
    let mut sites = vec![area(0.01, 0)];
    classify(&mut sites, &[retired.clone()]);
    assert_eq!(sites[0].operating_state, 2);
    assert_eq!(sites[0].operation_identity, "register/site");
    let active = observation(3511);
    let mut sites = vec![area(0.01, 0)];
    classify(&mut sites, &[retired, active]);
    assert_eq!(sites[0].operating_state, 1);
}

#[test]
fn unlinked_registers_cannot_date_one_tenants_closure_from_another_tenants_snapshot() {
    let mut retired = observation(2410);
    retired.identity = "register/steel".into();
    retired.evidence_identity = "register/steel/retired".into();
    retired.operating_state = 2;
    let mut active = observation(3511);
    active.observed_on = "2000-01-01".into();
    for observations in [vec![retired.clone(), active.clone()], vec![active, retired]] {
        let mut sites = vec![area(0.01, 0)];
        classify(&mut sites, &observations);
        assert_eq!(sites[0].operating_state, 0);
        assert_eq!(sites[0].activity, 3511);
        assert_eq!(sites[0].operating_until, None);
    }
}

#[test]
fn overlapping_footprints_with_different_country_ownership_are_not_duplicates() {
    let mut a = area(0.1, 0);
    a.classification = 1;
    a.activity = 3511;
    a.country = 1;
    for (country, suppressed) in [(1, 1), (2, 0)] {
        let mut b = a.clone();
        b.country = country;
        let mut sites = vec![a.clone(), b];
        classify(&mut sites, &[]);
        assert_eq!(
            sites.iter().filter(|s| s.suppressed != 0).count(),
            suppressed
        );
    }
}

#[test]
fn military_range_inside_factory_cannot_steal_point_observation() {
    let factory = area(0.1, 0);
    let range = area(0.01, physics::emission::industrial::SOURCE_MILITARY_RANGE);
    let mut sites = vec![factory, range];
    classify(&mut sites, &[observation(2410)]);
    assert_eq!(sites[0].activity, 2410);
    assert_eq!(sites[1].activity, 0);
}

#[test]
fn estate_gate_blocks_single_heavy_points_while_allowing_light_clusters_operators_and_concessions()
{
    // 1. Named multi-tenant estate (Zona Franca / Industrial Centre) blocks a single heavy point
    //    but still allows a light sector (2800).
    let mut zona_franca = area(0.1, 0);
    zona_franca.name = Some("Zona Franca de Barcelona".into());
    zona_franca.area_m2 = Some(2_360_000.0);
    let mut sites = vec![zona_franca.clone()];
    classify(&mut sites, &[observation(2011)]);
    assert_eq!(sites[0].activity, 0);
    let mut sites = vec![zona_franca];
    classify(&mut sites, &[observation(2800)]);
    assert_eq!(sites[0].activity, 2800);

    let mut haines = area(0.1, 0);
    haines.name = Some("Haines Industrial Centre and Complex".into());
    haines.area_m2 = Some(7_760_000.0);
    let mut sites = vec![haines];
    classify(&mut sites, &[observation(2451)]);
    assert_eq!(sites[0].activity, 0);

    // 2. Chemical parks without "chem" in the name (Industriepark Höchst) pass when >= 3 spatially
    //    distinct heavy points of the same division land inside; heavy-named estates (Industriepark
    //    Stahlwerk, Nanjing Chemical Industrial Park) pass directly via model.names.
    let mut hoechst = area(0.1, 0);
    hoechst.name = Some("Industriepark Höchst".into());
    hoechst.area_m2 = Some(2_208_000.0);
    let mut chem_points = Vec::new();
    for (k, offset) in [-0.02, 0.0, 0.02].into_iter().enumerate() {
        let mut o = observation(2011);
        o.identity = format!("register/chem-{k}");
        o.evidence_identity = o.identity.clone();
        o.latitude = offset;
        o.longitude = offset;
        chem_points.push(o);
    }
    let mut sites = vec![hoechst];
    classify(&mut sites, &chem_points);
    assert_eq!(sites[0].activity, 2011);

    // Three chemical plants among seven other tenants are tenants, not the estate's sector.
    let mut mixed = area(0.1, 0);
    mixed.name = Some("Example Industrial Park".into());
    mixed.area_m2 = Some(2_208_000.0);
    let mut tenants = chem_points.clone();
    for k in 0..7 {
        let mut o = observation(2800);
        o.identity = format!("register/light-{k}");
        o.evidence_identity = o.identity.clone();
        o.latitude = 0.05 - 0.01 * f64::from(k);
        o.longitude = -0.05;
        tenants.push(o);
    }
    let mut sites = vec![mixed.clone()];
    classify(&mut sites, &tenants);
    assert_eq!(sites[0].activity, 2800);
    // Tenants whose sector the tables do not map count too: three chemical plants among four
    // unmapped permits are not the estate's sector.
    let mut tenants = chem_points.clone();
    for k in 0..4 {
        let mut o = observation(0);
        o.identity = format!("register/unmapped-{k}");
        o.evidence_identity = o.identity.clone();
        o.latitude = 0.05 - 0.01 * f64::from(k);
        o.longitude = -0.05;
        tenants.push(o);
    }
    let mut sites = vec![mixed.clone()];
    classify(&mut sites, &tenants);
    assert_eq!(sites[0].activity, 0);
    // Half is enough and less is not: three chemical plants among six tenants, then among seven,
    // the light tenants standing at the chemical plants' own addresses.
    for (light, expected) in [(3, 2011), (4, 2800)] {
        let mut tenants = chem_points.clone();
        let addresses = chem_points
            .iter()
            .map(|chem| (chem.latitude, chem.longitude))
            .chain([(0.05, -0.05)]);
        for (k, (latitude, longitude)) in addresses.take(light).enumerate() {
            let mut o = observation(2800);
            o.identity = format!("register/neighbour-{k}");
            o.evidence_identity = o.identity.clone();
            (o.latitude, o.longitude) = (latitude, longitude);
            tenants.push(o);
        }
        let mut sites = vec![mixed.clone()];
        classify(&mut sites, &tenants);
        assert_eq!(sites[0].activity, expected, "{light} light tenants");
    }

    let mut stahlwerk = area(0.1, 0);
    stahlwerk.name = Some("Industriepark Stahlwerk".into());
    stahlwerk.area_m2 = Some(1_500_000.0);
    let mut sites = vec![stahlwerk];
    classify(&mut sites, &[observation(2410)]);
    assert_eq!(sites[0].activity, 2410);

    // Word-boundary match: "port of" must not match "Airport of Foo".
    let mut airport_of = area(0.1, 0);
    airport_of.name = Some("Airport of Example".into());
    airport_of.area_m2 = Some(1_500_000.0);
    let mut sites = vec![airport_of];
    classify(&mut sites, &[observation(2011)]);
    assert_eq!(sites[0].activity, 2011);

    // 3. An unnamed generic zone, however large, takes a single heavy point's sector: it is as
    //    often one works drawn as one polygon (Nippon Steel's Nagoya works, 717 ha) as an estate.
    let mut unnamed_over = area(0.1, 0);
    unnamed_over.area_m2 = Some(7_170_000.0);
    let mut sites = vec![unnamed_over.clone()];
    classify(&mut sites, &[observation(2410)]);
    assert_eq!(sites[0].activity, 2410);
    //    Half of the zone's points is enough and less is not: beside one tenant of another
    //    trade the steelworks still gives its sector, beside two the zone takes theirs. A power
    //    station needs its cluster of three there as on a named estate: one unit is a tenant's.
    let at = |activity: u16, k: u8| {
        let mut o = observation(activity);
        o.identity = format!("register/{activity}-{k}");
        o.evidence_identity = o.identity.clone();
        o.latitude = 0.01 * f64::from(k);
        o
    };
    for (tenants, expected) in [
        (vec![at(2410, 0), at(2562, 1)], 2410),
        (vec![at(2410, 0), at(2562, 1), at(2562, 2)], 2562),
        (vec![at(3511, 0)], 0),
        (vec![at(3511, 0), at(3511, 1), at(3511, 2)], 3511),
    ] {
        let mut sites = vec![unnamed_over.clone()];
        classify(&mut sites, &tenants);
        assert_eq!(sites[0].activity, expected);
    }

    let mut concession = area(0.2, 0);
    concession.role = REGISTRY_AREA;
    concession.source = "register".into();
    concession.activity = 700;
    concession.source_id = 10;
    concession.authority_rank = 4;
    concession.classification = 1;
    concession.classification_admitted = 1;
    concession.operating_state = 1;
    concession.observed_on = "2001-01-01".into();
    let mut sites = vec![unnamed_over];
    classify(&mut sites, &[concession]);
    assert_eq!(sites[0].activity, 700);
}

#[test]
fn power_isolation_office_override_coal_precedence_and_scoped_closures() {
    // Shared town names, non-power factories and "General Electric Plant" never accept CHP 3511.
    for (site_name, obs_name, subtype) in [
        ("Volkswagenwerk Wolfsburg", "Heizkraftwerk Wolfsburg", 2),
        ("Opel-Werk Rüsselsheim", "Kraftwerk Rüsselsheim", 0),
        ("Werk Mannheim", "Grosskraftwerk Mannheim", 0),
        (
            "Zakład Mebli Giętych \"Fameg\"",
            "Elektrociepłownia w Radomsku",
            0,
        ),
        ("General Electric Plant", "GE Power CHP", 0),
        ("papírna Mondi Štětí", "Mondi Štětí Energetika", 0),
    ] {
        let mut site = area(0.05, 0);
        site.name = Some(site_name.into());
        site.site_subtype = subtype;
        let mut chp = observation(3511);
        chp.name = Some(obs_name.into());
        let mut sites = vec![site];
        classify(&mut sites, &[chp]);
        assert_eq!(sites[0].activity, 0, "{site_name} must reject {obs_name}");
    }

    // Unnamed telecom data centre rejects 3511; explicit SUBTYPE_POWER rejects 6200 and takes 3511.
    let mut dc = area(0.05, 0);
    dc.osm_tags = r#"{"landuse":"industrial","telecom":"data_center"}"#.into();
    let mut sites = vec![dc];
    classify(&mut sites, &[observation(3511)]);
    assert_eq!(sites[0].activity, 0);

    let mut hayden = area(0.05, 0);
    hayden.name = Some("Hayden Station".into());
    hayden.site_subtype = physics::emission::industrial::SUBTYPE_POWER;
    let mut eia = observation(3511);
    eia.identity = "register/eia".into();
    eia.evidence_identity = eia.identity.clone();
    eia.authority_edition = 2025;
    let mut echo_office = observation(6200);
    echo_office.identity = "register/echo".into();
    echo_office.evidence_identity = echo_office.identity.clone();
    echo_office.authority_edition = 2026;
    let mut sites = vec![hayden];
    classify(&mut sites, &[eia, echo_office]);
    assert_eq!(sites[0].activity, 3511);

    // An office tag (subtype 11) is a fallback that a steel register overrides.
    let mut office_steel = area(0.05, 0);
    office_steel.name = Some("Example Stahlwerk GmbH".into());
    office_steel.site_subtype = 11;
    let mut sites = vec![office_steel];
    classify(&mut sites, &[observation(2410)]);
    assert_eq!(sites[0].activity, 2410);

    // Coal from GEM (333) or MSHA (343) beats a higher-rank MSHA quarry (343, 810).
    let mut gem_coal = observation(510);
    gem_coal.identity = "register/gem-coal".into();
    gem_coal.evidence_identity = gem_coal.identity.clone();
    gem_coal.source_id = 333;
    gem_coal.authority_rank = 4;
    let mut msha_quarry = observation(810);
    msha_quarry.identity = "register/msha-quarry".into();
    msha_quarry.evidence_identity = msha_quarry.identity.clone();
    msha_quarry.source_id = 343;
    msha_quarry.authority_rank = 5;
    let mut sites = vec![area(0.05, 1)];
    classify(&mut sites, &[msha_quarry.clone(), gem_coal]);
    assert_eq!(sites[0].activity, 510);

    // Rooftop solar PV (3599) cannot downgrade named warehouses/estates, while a solar-named site
    // accepts it cleanly.
    for (site_name, expected) in [
        ("Haines Industrial Centre and Complex", 0),
        ("Walmart Distribution Center", 0),
        ("Sun Peak Solar Park", 3599),
    ] {
        let mut site = area(0.05, 0);
        site.name = Some(site_name.into());
        let mut sites = vec![site];
        classify(&mut sites, &[observation(3599)]);
        assert_eq!(sites[0].activity, expected, "solar 3599 on {site_name}");
    }

    // On an unnamed 25 ha site a megawatt of solar panels is a roof and ten are a solar farm; a
    // 20 MW boiler house is a mill's and 400 MW are a power station; a small hydro plant and a
    // unit whose register gives no capacity classify as before.
    for (activity, kilowatts, expected) in [
        (3599, Some(1_000.0), 0),
        (3599, Some(10_000.0), 3599),
        (3511, Some(20_000.0), 0),
        (3511, Some(400_000.0), 3511),
        (3512, Some(4_000.0), 3512),
        (3511, None, 3511),
    ] {
        let mut unit = observation(activity);
        unit.capacity = kilowatts;
        let mut sites = vec![area(0.05, 0)];
        classify(&mut sites, &[unit]);
        assert_eq!(
            sites[0].activity, expected,
            "{activity} at {kilowatts:?} kW"
        );
    }
    // The size is the site's: the megawatt that is a roof on 25 ha is a solar farm on one hectare.
    // A farm's units add up, and the same array in two registers is still one array.
    let megawatt = |identity: &str, source_id: u16| {
        let mut unit = observation(3599);
        unit.identity = identity.into();
        unit.evidence_identity = identity.into();
        unit.capacity = Some(1_000.0);
        unit.source_id = source_id;
        unit
    };
    let (a, b, c) = (
        megawatt("register/a", 10),
        megawatt("register/b", 10),
        megawatt("register/c", 10),
    );
    let (other, third) = (
        megawatt("register/other", 11),
        megawatt("register/third", 12),
    );
    for (half_width, units, expected) in [
        (0.01, vec![a.clone()], 3599),
        (0.03, vec![a.clone()], 0),
        (0.03, vec![a.clone(), b, c], 3599),
        (0.03, vec![a, other, third], 0),
    ] {
        let mut sites = vec![area(half_width, 0)];
        classify(&mut sites, &units);
        assert_eq!(
            sites[0].activity,
            expected,
            "{} units on {half_width}",
            units.len()
        );
    }

    // An abandoned mine or extraction well silences a quarry, never a non-mine facility or estate,
    // and a single closed tenant never silences a multi-tenant estate.
    let mut retired_mine = observation(810);
    retired_mine.operating_state = 2;
    retired_mine.operating_until = Some("2001-06-01".into());
    let mut proving_ground = area(0.05, 0);
    proving_ground.name = Some("Chelsea Proving Ground".into());
    let mut sites = vec![proving_ground];
    classify(&mut sites, &[retired_mine.clone()]);
    assert_eq!(sites[0].operating_state, 0);
    let mut quarry = vec![area(0.05, 1)];
    classify(&mut quarry, &[retired_mine]);
    assert_eq!(quarry[0].operating_state, 2);

    let mut retired_well = observation(600);
    retired_well.operating_state = 2;
    retired_well.operating_until = Some("2001-06-01".into());
    // 25 ha and unnamed: no estate, so only the extractive scope keeps the factory emitting.
    let mut sites = vec![area(0.05, 0)];
    classify(&mut sites, &[retired_well]);
    assert_eq!(sites[0].operating_state, 0);

    let mut retired_tenant = observation(2500);
    retired_tenant.operating_state = 2;
    retired_tenant.operating_until = Some("2001-06-01".into());
    let mut park = area(0.05, 0);
    park.name = Some("Example Industrial Park".into());
    park.area_m2 = Some(500_000.0);
    let mut sites = vec![park];
    classify(&mut sites, &[retired_tenant]);
    assert_eq!(sites[0].operating_state, 0);

    // Unspaced CJK power-plant names still match power-site isolation and retired closures, while
    // short Latin tokens like "huta" require word boundaries in infer_names.
    let mut cn_plant = area(0.05, 0);
    cn_plant.name = Some("大唐淮北发电厂(已停运)".into());
    let mut cn_retired = observation(3511);
    cn_retired.operating_state = 2;
    cn_retired.operating_until = Some("2001-06-01".into());
    let mut sites = vec![cn_plant];
    classify(&mut sites, &[cn_retired]);
    assert_eq!(sites[0].operating_state, 2);

    let mut inferred = [
        ("Centro Industrial La Chutana", 0),
        ("MIDC Khutala", 0),
        ("Huta Pokój", 2400),
    ]
    .map(|(name, _)| {
        let mut s = area(0.05, 0);
        s.name = Some(name.into());
        s
    });
    model().infer_names(&mut inferred);
    assert_eq!(inferred[0].activity, 0, "La Chutana must not match huta");
    assert_eq!(inferred[1].activity, 0, "MIDC Khutala must not match huta");
    assert_eq!(inferred[2].activity, 2400, "Huta Pokój matches huta");
}
