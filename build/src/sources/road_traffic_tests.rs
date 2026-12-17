//! Tests for `road_traffic`.

use super::*;
use crate::source_tables::SourceTables;

#[test]
fn a_streets_bus_service_grows_with_its_trip_ends_between_its_floor_and_its_bound() {
    let model = &SourceTables::test_fixture().bus_model;
    assert_eq!(bus_service_share(model, 100_000.0), 1.0);
    assert!((bus_service_share(model, 4_000.0) - 0.217).abs() < 0.001);
    assert_eq!(bus_service_share(model, 0.0), model.least_service);
    assert!((bus_service_share(model, 600_000.0) - 2.338).abs() < 0.001);
    assert_eq!(
        bus_service_share(model, 5e6),
        bus_service_share(model, 600_000.0)
    );
}

#[test]
fn major_roads_grow_with_the_buildings_and_lanes_around() {
    let models = &SourceTables::test_fixture().road_models;
    let model = &models.major[2];
    let at = |boxes: [f64; 3], lanes: f64| {
        (model.intercept[1]
            + model
                .slopes
                .iter()
                .zip(boxes)
                .map(|(s, trip_ends)| s * (trip_ends + 100.0).ln())
                .sum::<f64>()
            + models.major_ln_lanes * lanes.ln())
        .exp()
    };
    // A two-lane urban primary road in a city (50,000 trip ends within 1 km, 500,000 within
    // 5 km, 2 M within 15 km): about 9,600 a day, like the counted ones of dense European
    // areas (12,000-14,000 across both directions); four lanes 1.5 times that.
    let city = [5e4, 5e5, 2e6];
    assert!(
        (8_000.0..12_000.0).contains(&at(city, 2.0)),
        "{}",
        at(city, 2.0)
    );
    assert!((at(city, 4.0) / at(city, 2.0) - 2f64.powf(models.major_ln_lanes)).abs() < 1e-9);
    let village = [500.0, 5e3, 5e4];
    assert!(
        at(village, 2.0) < at(city, 2.0) / 2.0,
        "{}",
        at(village, 2.0)
    );
    assert!(models.major_countries.windows(2).all(|w| w[0] < w[1]));
    assert!(!models.major_countries.contains(b"TH") && models.major_countries.contains(b"MX"));
    assert_eq!(major_group(11), Some(3));
    assert_eq!(major_group(3), None);
}

/// A ramp whose count is its main road's takes the model, in Thailand too; a class prior only
/// where the model beat the priors, a country default's total never.
#[test]
fn a_copied_count_takes_the_major_model_everywhere() {
    let models = &SourceTables::test_fixture().road_models;
    assert!(major_model_replaces(models, Guess::Copy, *b"CZ"));
    assert!(major_model_replaces(models, Guess::Copy, *b"TH"));
    assert!(major_model_replaces(models, Guess::ClassPrior, *b"CZ"));
    assert!(!major_model_replaces(models, Guess::ClassPrior, *b"TH"));
    assert!(!major_model_replaces(models, Guess::Fallback, *b"CZ"));
}

#[test]
fn thai_rural_road_refs_are_told_from_other_refs() {
    let models = &SourceTables::test_fixture().road_models;
    for reference in ["สฎ.6038", "กบ. 4038", "นธ.6037;3060", "อ.1234"] {
        assert!(thai_rural_road_ref(reference), "{reference}");
    }
    for reference in ["4169", "สฎ.603", "Sukhumvit", "", "สฎ6038", "AH2"] {
        assert!(!thai_rural_road_ref(reference), "{reference}");
    }
    // The network's tertiary roads carry about 1,900 a day at the counted rows' median
    // 33,000 trip ends within 5 km in the country, 2,600 in towns at 50,000; its secondary
    // roads 3,700 at their median 53,000.
    let at = |model: &MainModel, built_up: u8, around: f64| {
        (by_built_up(model.intercept, built_up) + model.slope * around.ln()).exp()
    };
    let regional = &models.regional_main[0].models;
    let [secondary, tertiary] = [&regional[0], &regional[1]];
    for (value, range) in [
        (at(tertiary, 1, 32_700.0), 1_700.0..2_000.0),
        (at(tertiary, 2, 50_000.0), 2_400.0..2_800.0),
        (at(secondary, 1, 53_400.0), 3_400.0..4_000.0),
    ] {
        assert!(range.contains(&value), "{value}");
    }
}

/// A residential street in a town that a bus line runs along, or a two-way one that is a
/// shortcut between main roads, collects what passes through, as the town's unclassified streets
/// do, and keeps its routed trips where they are more; another street without a line, a one-way
/// street without a line, a living street or service road, and any street outside a town or
/// where the built-up area is unknown, its routed trips alone.
#[test]
fn a_town_street_that_is_a_shortcut_takes_the_unclassified_streets_traffic() {
    let models = &SourceTables::test_fixture().road_models;
    let square = Square { x: 276, y: 173 };
    let grids = std::collections::HashMap::from([(
        square,
        vec![10.0f32; crate::traffic::GRID_SIDE * crate::traffic::GRID_SIDE],
    )]);
    // Rows: a calm street, a busy one, a shortcut between two main roads.
    let traffic = BuildingTraffic {
        traffic: SquareTraffic {
            flows: vec![59.0, 4_000.0, 59.0],
            shortcut: vec![false, false, true],
            grid: Vec::new(),
        },
        surroundings: Surroundings::from_grids(square, &grids),
    };
    // The square's middle: z30 eastings from the west, northings from the south.
    let middle = ((276 << 21) + (1 << 20), ((512 - 174) << 21) + (1 << 20));
    let czechia = u16::from_le_bytes(*b"CZ");
    let total = |row, class, built_up, oneway, bus_line| {
        traffic
            .total(
                models,
                row,
                (class, built_up, oneway, bus_line),
                (middle, czechia, Guess::ClassPrior),
                (false, 0),
            )
            .unwrap()
    };
    let unclassified = total(0, UNCLASSIFIED, URBAN, false, false);
    assert!((300.0..4_000.0).contains(&unclassified), "{unclassified}");
    assert_eq!(total(0, RESIDENTIAL, URBAN, false, true), unclassified);
    assert_eq!(total(1, RESIDENTIAL, URBAN, false, true), 4_000.0);
    // One way, it takes the two-way street's traffic, not the one-way unclassified street's.
    assert_eq!(total(0, RESIDENTIAL, URBAN, true, true), unclassified);
    assert!(total(0, UNCLASSIFIED, URBAN, true, false) > unclassified);
    assert_eq!(total(0, RESIDENTIAL, URBAN, false, false), 59.0);
    // A shortcut between two main roads, two-way, with no line.
    assert_eq!(total(2, RESIDENTIAL, URBAN, false, false), unclassified);
    assert_eq!(total(2, RESIDENTIAL, URBAN, true, false), 59.0);
    for built_up in [0, 1] {
        assert_eq!(total(0, RESIDENTIAL, built_up, false, true), 59.0);
        assert_eq!(total(2, RESIDENTIAL, built_up, false, false), 59.0);
    }
    for local_class in [6, 7] {
        assert_eq!(total(0, local_class, URBAN, false, true), 59.0);
        assert_eq!(total(2, local_class, URBAN, false, false), 59.0);
    }
}

#[test]
fn main_classes_scale_with_the_trip_ends_around_them() {
    let models = &SourceTables::test_fixture().road_models;
    let tertiary = models.main.iter().find(|m| m.class == 4).unwrap();
    // Twice the trip ends around: 2^0.388 = 1.31 times the traffic.
    let at = |around: f64| (tertiary.intercept[1] + tertiary.slope * f64::ln(around)).exp();
    assert!((at(2e6) / at(1e6) - 2f64.powf(0.388)).abs() < 1e-9);
    // An urban tertiary road among a million trip ends: 9,500 vehicles a day.
    assert!((at(1e6) - 9_478.0).abs() < 5.0, "{}", at(1e6));
}
