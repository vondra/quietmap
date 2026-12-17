//! Road pieces of the dev4 prepared tree as sources: the speed cascade, CNOSSOS-EU emission per
//! period computed here once, and the display record of the road group.

use super::bus::BusRoutes;
use super::count_plausibility::held_counts;
use super::decks::Decks;
use super::motorcycles::{LocalMotorcycles, country_share};
use super::period_shares::period_shares;
use super::road_junctions::{Junctions, row_junctions, traffic_signals};
use super::road_slope::{SquareHeights, WayRow, chains, row_slopes};
use super::road_traffic::{BuildingTraffic, Guess, thai_rural_road_ref};
use super::tagged_speeds::tagged_speed_kmh;
use super::{Converted, Reach, fields, group_key, metres, split_at_tile_edges};
use crate::arrow_io::column_ref as col;
use crate::climate::Temperature;
use crate::dev4::{Dev4, Square, require_stamp, z30_corner_degrees, z30_to_global};
use crate::roads::signs::{DERESTRICTED_CODE, fastest_legal_kmh, signed_speed};
use crate::source_tables::SourceTables;
use arrow_array::cast::AsArray;
use arrow_array::types::{Float64Type, Int16Type, Int32Type, Int64Type, UInt8Type, UInt16Type};
use physics::bands::{BANDS, PERIOD_HOURS, PERIODS};
use physics::emission::road::{CategoryFlow, Junction, VehicleCategory, line_emission_db};
use physics::emission::road_surface::{
    BRUSHED_CONCRETE, HARD_ELEMENTS, HARD_ELEMENTS_HERRINGBONE, REFERENCE_SURFACE, RoadSurface,
    car_effect_db,
};
use tiles::sources::{
    Attribute, BUILDING_TRAFFIC_SOURCE_ID, GUESSED_SPLIT_SOURCES, Layer, PRIOR_SOURCE_ID,
    SERVICE_TREE_SOURCE_ID,
};

/// Source height above the carriageway (CNOSSOS-EU 2.4.1).
const ROAD_SOURCE_HEIGHT_M: f64 = 0.05;
/// Platform half-width per lane and shoulder (lanes x 3.5 m / 2 + 1.5 m), two lanes if untagged.
const PLATFORM_HALF_LANE_M: f64 = 1.75;
const PLATFORM_SHOULDER_M: f64 = 1.5;
pub(super) const DEFAULT_LANES: u8 = 2;
/// The speed of a derestricted road (`maxspeed=none`).
pub(crate) const DERESTRICTED_SPEED_KMH: f64 = 130.0;
/// dev4's `junction` code of a roundabout row.
const ROUNDABOUT_CODE: u8 = 1;
/// dev4 class codes 0-12.
const CLASS_NAMES: [&str; 13] = [
    "motorway",
    "trunk",
    "primary",
    "secondary",
    "tertiary",
    "residential",
    "living_street",
    "service",
    "track",
    "unclassified",
    "motorway_link",
    "trunk_link",
    "primary_link",
];
const CLASS_DEFAULT_SPEED_KMH: [f64; 13] = [
    100.0, 70.0, 50.0, 50.0, 50.0, 30.0, 20.0, 20.0, 20.0, 50.0, 60.0, 50.0, 50.0,
];
/// The extractor's surface codes: asphalt (or none), sett, cobblestone or paving stones, concrete,
/// gravel or compacted or unpaved.
const SURFACE_NAMES: [&str; 5] = ["asphalt", "sett", "paving_stones", "concrete", "unpaved"];
/// Their CNOSSOS-EU surfaces (Table F-4): setts are hard elements not in herring-bone (NL11), the
/// code that holds paving stones (most of its length) and cobblestones hard elements in
/// herring-bone (NL10), concrete brushed down concrete (NL06); unpaved roads, which the table has
/// not, keep dev4's flat 2 dB on rolling noise.
const SURFACES: [RoadSurface; 5] = [
    REFERENCE_SURFACE,
    HARD_ELEMENTS,
    HARD_ELEMENTS_HERRINGBONE,
    BRUSHED_CONCRETE,
    RoadSurface {
        alpha: [[2.0; BANDS]; 3],
        ..REFERENCE_SURFACE
    },
];
use crate::codes::ALL_CATEGORIES_ESTIMATED;
/// The medium and heavy shares (%) of local streets, as dev4's service tree splits them.
const LOCAL_SHARES: [f64; 2] = [1.0, 2.0];

/// The medium and heavy shares (fractions) of a class at a built-up code (1 rural, 2 urban,
/// unknown the mean of both).
fn counted_shares(tables: &SourceTables, class: usize, built_up: u8) -> [f64; 2] {
    let road = match class {
        10 => 0,
        11 => 1,
        12 => 2,
        main if main < 5 => main,
        _ => return LOCAL_SHARES.map(|percent| percent / 100.0),
    };
    let Some(&[rural, urban]) = tables.counted_class_shares.get(road) else {
        return LOCAL_SHARES.map(|percent| percent / 100.0);
    };
    std::array::from_fn(|k| {
        let percent = match built_up {
            1 => rural[k],
            2 => urban[k],
            _ => 0.5 * (rural[k] + urban[k]),
        };
        percent / 100.0
    })
}

/// The daily flows (light, medium, heavy, motorcycles) of a row whose four categories are all a
/// guess ([`GUESSED_SPLIT_SOURCES`]): a class prior of a secondary or tertiary row in a country
/// with representative counts takes that country's cell and its medium and heavy shares
/// (motorcycles scaled with the flow); any other keeps its flow and motorcycles and takes the
/// counted medium and heavy shares of its class. Every other row keeps `prior`.
fn country_flows(
    tables: &SourceTables,
    prior: [f64; 4],
    class: usize,
    built_up: u8,
    country_iso: u16,
    source_id: u16,
    estimated: u8,
) -> [f64; 4] {
    if estimated != ALL_CATEGORIES_ESTIMATED || !GUESSED_SPLIT_SOURCES.contains(&source_id) {
        return prior;
    }
    let split = |total: f64, motorcycles: f64, [medium, heavy]: [f64; 2]| {
        let (medium, heavy) = (total * medium, total * heavy);
        [
            (total - medium - heavy - motorcycles).max(0.0),
            medium,
            heavy,
            motorcycles,
        ]
    };
    let total = prior.iter().sum::<f64>();
    let row = class.checked_sub(3).filter(|row| *row < 2);
    let iso = country_iso.to_le_bytes();
    let country = (tables.class_priors.get(iso), tables.class_shares.get(iso));
    let (Some(row), PRIOR_SOURCE_ID, (Some(cells), Some(shares))) = (row, source_id, country)
    else {
        return split(total, prior[3], counted_shares(tables, class, built_up));
    };
    let cell = usize::from(built_up.min(2));
    let scale = cells[row][cell] / tables.road_preparation_priors[row][cell];
    // Unknown built-up takes the mean of the rural and urban shares.
    let share = |k: usize| {
        let [rural, urban] = [shares[row][0][k], shares[row][1][k]];
        let percent = match built_up {
            1 => rural,
            2 => urban,
            _ => 0.5 * (rural + urban),
        };
        percent / 100.0
    };
    split(total * scale, prior[3] * scale, [share(0), share(1)])
}

/// The daily flows (light, medium, heavy, motorcycles) of a modelled `total`: the counted
/// medium and heavy shares of the class; the motorcycles are set by [`with_motorcycles`].
fn modelled_flows(tables: &SourceTables, total: f64, class: usize, built_up: u8) -> [f64; 4] {
    let [medium, heavy] = counted_shares(tables, class, built_up).map(|share| share * total);
    [(total - medium - heavy).max(0.0), medium, heavy, 0.0]
}

/// Guessed flows with `share` of their vehicles motorcycles, taken from the light vehicles (the
/// trips the buildings make, and dev4's priors, count every motor vehicle).
fn with_motorcycles(flows: [f64; 4], share: f64) -> [f64; 4] {
    let total: f64 = flows.iter().sum();
    let others = flows[1] + flows[2];
    let motorcycles = (total * share).min((total - others).max(0.0));
    [
        (total - others - motorcycles).max(0.0),
        flows[1],
        flows[2],
        motorcycles,
    ]
}

/// The rows whose count is a main road's copy (`road_copies`): the counted rows, their ends, ways'
/// nodes and roads' cross-sections, and the rows in tunnels, at the latitude of the first.
pub(crate) fn copied_counts(
    table: &crate::dev4::Table,
) -> Result<std::collections::HashSet<usize>, String> {
    let (mut counted, mut tunnels) = (Vec::new(), Vec::new());
    let mut first = 0;
    for batch in &table.batches {
        let i32s = |name| col(batch, name).map(|a| a.as_primitive::<Int32Type>());
        let f64s = |name| col(batch, name).map(|a| a.as_primitive::<Float64Type>());
        let (start_x, start_y, end_x, end_y) = (
            i32s("start_gx")?,
            i32s("start_gy")?,
            i32s("end_gx")?,
            i32s("end_gy")?,
        );
        let class = col(batch, "road_class")?.as_primitive::<UInt8Type>();
        let oneway = col(batch, "oneway")?.as_primitive::<UInt8Type>();
        let estimated = col(batch, "traffic_estimated")?.as_primitive::<UInt8Type>();
        let source_id = col(batch, "source_id")?.as_primitive::<UInt16Type>();
        let names = col(batch, "name")?.as_string::<i32>();
        let aadt = [
            f64s("aadt_light")?,
            f64s("aadt_medium")?,
            f64s("aadt_heavy")?,
            f64s("aadt_moto")?,
        ];
        let cross_section = f64s("cross_section_aadt")?;
        let tunnel = col(batch, "tunnel")?.as_boolean();
        let (first_node, last_node) = (
            col(batch, "way_start_node")?.as_primitive::<Int64Type>(),
            col(batch, "way_end_node")?.as_primitive::<Int64Type>(),
        );
        for row in 0..batch.num_rows() {
            let source = source_id.value(row);
            let vehicles: f64 = aadt.iter().map(|column| column.value(row)).sum();
            let ends = [
                (start_x.value(row), start_y.value(row)),
                (end_x.value(row), end_y.value(row)),
            ];
            let nodes = [first_node.value(row), last_node.value(row)];
            if tunnel.value(row) {
                tunnels.push(super::road_copies::TunnelRow {
                    class: class.value(row),
                    ends,
                    nodes,
                });
            }
            if source == PRIOR_SOURCE_ID || guessed(source, estimated.value(row)) || vehicles <= 0.0
            {
                continue;
            }
            counted.push(super::road_copies::CountedRow {
                row: first + row,
                class: class.value(row),
                oneway: oneway.value(row) != 0,
                name: names.value(row).to_string(),
                ends,
                nodes,
                vehicles,
                cross_section: if cross_section.value(row) > 0.0 {
                    cross_section.value(row)
                } else {
                    vehicles
                },
            });
        }
        first += batch.num_rows();
    }
    let latitude = counted.first().map_or(0.0, |row| {
        z30_corner_degrees(row.ends[0].0, row.ends[0].1).0
    });
    Ok(super::road_copies::copied_counts(
        &counted, &tunnels, latitude,
    ))
}

/// The square's counted rows that count motorcycles, by class group, but those whose count is a
/// main road's copy (`copies`, rows of the table).
fn local_motorcycles(
    table: &crate::dev4::Table,
    copies: &std::collections::HashSet<usize>,
) -> Result<LocalMotorcycles, String> {
    let mut local = LocalMotorcycles::default();
    let mut batch_first_row = 0;
    for batch in &table.batches {
        let class = col(batch, "road_class")?.as_primitive::<UInt8Type>();
        let estimated = col(batch, "traffic_estimated")?.as_primitive::<UInt8Type>();
        let source_id = col(batch, "source_id")?.as_primitive::<UInt16Type>();
        let observation_estimated = batch
            .column_by_name("traffic_observation_estimated")
            .map(|a| a.as_primitive::<UInt8Type>());
        let aadt = ["aadt_light", "aadt_medium", "aadt_heavy", "aadt_moto"]
            .map(|name| col(batch, name).map(|a| a.as_primitive::<Float64Type>()));
        let aadt = [
            aadt[0].clone()?,
            aadt[1].clone()?,
            aadt[2].clone()?,
            aadt[3].clone()?,
        ];
        let observation_id = batch
            .column_by_name("traffic_observation_id")
            .map(|a| a.as_string::<i32>());
        let measured = batch
            .column_by_name("traffic_observation_measured")
            .map(|a| a.as_boolean());
        for row in 0..batch.num_rows() {
            let counted = observation_estimated.map_or_else(
                || super::motorcycles::counted(source_id.value(row), estimated.value(row)),
                |status| status.value(row) & 9 == 0,
            );
            if counted && !copies.contains(&(batch_first_row + row)) {
                let class_index = usize::from(class.value(row)).min(CLASS_NAMES.len() - 1);
                let flows = std::array::from_fn(|k| aadt[k].value(row));
                if let Some(identities) = observation_id {
                    if source_id.value(row) != crate::roads::CONTINUITY_SOURCE
                        && measured.is_some_and(|c| c.value(row))
                    {
                        local.add_observation(
                            source_id.value(row),
                            identities.value(row),
                            class_index,
                            flows,
                        );
                    }
                } else {
                    local.add(class_index, flows);
                }
            }
        }
        batch_first_row += batch.num_rows();
    }
    Ok(local)
}

/// Whether dev4 guessed a row's traffic: all four categories estimated by a class prior, a
/// country default, a classification fallback or the service tree.
pub(crate) fn guessed(source_id: u16, estimated: u8) -> bool {
    estimated == ALL_CATEGORIES_ESTIMATED
        && (GUESSED_SPLIT_SOURCES.contains(&source_id) || source_id == SERVICE_TREE_SOURCE_ID)
}

/// The battery-electric share (fraction) of a country's cars.
fn electric_share(tables: &SourceTables, country_iso: u16) -> f64 {
    let iso = country_iso.to_le_bytes();
    tables.electric_percent.get(iso).copied().unwrap_or(0.0) / 100.0
}

/// Global truck/bus limit where the admitted table has no country row (km/h).
const HEAVY_SPEED_CAP_KMH: f64 = 80.0;

/// The speed of medium and heavy vehicles (lorries and buses) on a road of `base_speed` in a
/// country: on a rural single carriageway selected by [`free_flows_below_limit`] they take DfT
/// SPE0102's HGV free-flow share of the 60 mph rural single-carriageway limit (47.93 / 60 = 0.799,
/// where HGVs over 7.5 t have a 50 mph limit, applied to medium and heavy vehicles including buses
/// as a proxy), still under their national cap.
fn heavy_speed(
    tables: &SourceTables,
    base_speed: f64,
    rural_free_flow: bool,
    country_iso: u16,
) -> f64 {
    let iso = country_iso.to_le_bytes();
    let cap = tables
        .heavy_speeds
        .get(iso)
        .copied()
        .unwrap_or(HEAVY_SPEED_CAP_KMH);
    let speed = if rural_free_flow {
        base_speed * tables.rural_free_flow[1]
    } else {
        base_speed
    };
    speed.min(cap)
}

/// A road's day, evening and night shares of its daily vehicles, all categories together (the
/// popup's passes per hour), to three decimals.
/// The day, evening and night shares of a category's `vehicles` a day of which `buses` are a row's
/// buses: they run on their timetables' shares, the rest (lorries) on `lorry_shares`.
fn with_buses(
    tables: &SourceTables,
    lorry_shares: [f64; PERIODS],
    vehicles: f64,
    buses: f64,
) -> [f64; PERIODS] {
    std::array::from_fn(|period| {
        ((vehicles - buses) * lorry_shares[period] + buses * tables.bus_model.period_shares[period])
            / vehicles.max(f64::MIN_POSITIVE)
    })
}

/// Of each category (light, medium, heavy, motorcycles) and period the share driving on
/// electricity: the country's battery-electric cars, and among a row's medium and heavy vehicles
/// (`daily` a day at `shares`) the trolleybuses of `wired`, which run on the buses' period shares.
fn electric_shares(
    tables: &SourceTables,
    electric_cars: f64,
    (daily, shares): ([f64; 4], &[[f64; PERIODS]; 4]),
    wired: [f64; 2],
) -> [[f64; PERIODS]; 4] {
    std::array::from_fn(|category| {
        std::array::from_fn(|period| match category {
            0 => electric_cars,
            1 | 2 if daily[category] * shares[category][period] > 0.0 => {
                wired[category - 1] * tables.bus_model.period_shares[period]
                    / (daily[category] * shares[category][period])
            }
            _ => 0.0,
        })
    })
}

fn road_period_shares(daily: [f64; 4], shares: &[[f64; PERIODS]; 4]) -> [f64; PERIODS] {
    let total: f64 = daily.iter().sum();
    std::array::from_fn(|p| {
        let share = if total > 0.0 {
            (0..4).map(|c| daily[c] * shares[c][p]).sum::<f64>() / total
        } else {
            shares[0][p]
        };
        (share * 1_000.0).round() / 1_000.0
    })
}

/// A national rural limit: this fast or faster (km/h).
const RURAL_LIMIT_FROM_KMH: f64 = 80.0;

/// Whether a row's vehicles drive at the rural free-flow share: a two-way rural row other than a
/// motorway or motorway link at or above `max(80 km/h, national_kmh)`. Because an unknown national
/// rural limit is passed as `0`, rural roads at 80 km/h or more in countries without a listed
/// national rural limit (such as FR, GB and US in 2024) are also accepted; a lower posted limit
/// below the national rural limit is driven as posted.
fn free_flows_below_limit(
    class_index: usize,
    built_up: u8,
    oneway: bool,
    limit_kmh: f64,
    national_kmh: f64,
) -> bool {
    built_up == 1
        && !oneway
        && !matches!(class_index, 0 | 10)
        && limit_kmh >= RURAL_LIMIT_FROM_KMH.max(national_kmh)
}

/// The country's legal limit for main classes (km/h; urban or rural by the row's built-up flag, 0
/// for unknown density, other classes and countries without a table). A trunk in a built-up area
/// takes the urban limit like any street there; elsewhere the country's motorroad limit where it
/// has one.
fn legal_speed(tables: &SourceTables, class: usize, country_iso: u16, built_up: u8) -> u8 {
    let iso = country_iso.to_le_bytes();
    let legal = tables.legal_speeds.get(iso).copied();
    legal.map_or(0, |[urban, rural, motorway, motorroad]| match class {
        0 => motorway,
        1 if built_up == 2 => urban,
        1 if motorroad > 0 => motorroad,
        1 => rural,
        2 | 3 | 4 | 9 => match built_up {
            2 => urban,
            1 => rural,
            _ => 0,
        },
        _ => 0,
    })
}

/// The speed of an untagged road: the country's legal limit ([`legal_speed`]), else the class
/// default, or the country's median signed speed of the class where it is lower. A main class whose
/// limit the country's table lacks (the United States, Canada, Brazil's towns) takes the median
/// sign either way: half of the United States' rural primary rows are unsigned, driven at the
/// class's 50 km/h where the signed ones' median is 89 (55 mph).
pub(crate) fn default_speed(
    tables: &SourceTables,
    class: usize,
    country_iso: u16,
    built_up: u8,
) -> (f64, &'static str) {
    let value = legal_speed(tables, class, country_iso, built_up);
    let (speed, source) = if value > 0 {
        (f64::from(value), "country_legal_default")
    } else {
        (CLASS_DEFAULT_SPEED_KMH[class], "default_by_class")
    };
    match tagged_speed_kmh(tables, class, country_iso, built_up) {
        Some(tagged) if tagged < speed || (value == 0 && matches!(class, 2 | 3 | 4 | 9)) => {
            (tagged, "tagged_median")
        }
        _ => (speed, source),
    }
}

/// The rows of every way, whichever batches they are in, and the table's row count; with `reach`
/// only the ways with a row reaching into it (no other row is converted).
fn way_rows(
    table: &crate::dev4::Table,
    reach: Option<Reach>,
) -> Result<(std::collections::HashMap<i64, Vec<WayRow>>, usize), String> {
    let mut ways: std::collections::HashMap<i64, Vec<WayRow>> = std::collections::HashMap::new();
    let mut wanted = std::collections::HashSet::new();
    let mut first_row = 0;
    for batch in &table.batches {
        let i32s = |name| col(batch, name).map(|a| a.as_primitive::<Int32Type>());
        let (start_x, start_y, end_x, end_y) = (
            i32s("start_gx")?,
            i32s("start_gy")?,
            i32s("end_gx")?,
            i32s("end_gy")?,
        );
        let osm_id = col(batch, "osm_id")?.as_primitive::<Int64Type>();
        let segment_index = col(batch, "segment_idx")?.as_primitive::<Int16Type>();
        let (tunnel, bridge) = (
            col(batch, "tunnel")?.as_boolean(),
            col(batch, "bridge")?.as_boolean(),
        );
        for row in 0..batch.num_rows() {
            let (start, end) = (
                (start_x.value(row), start_y.value(row)),
                (end_x.value(row), end_y.value(row)),
            );
            if reach.is_none_or(|reach| {
                reach.touches(z30_to_global(start.0, start.1), z30_to_global(end.0, end.1))
            }) {
                wanted.insert(osm_id.value(row));
            }
            ways.entry(osm_id.value(row)).or_default().push(WayRow {
                row: first_row + row,
                segment_index: segment_index.value(row),
                start: z30_corner_degrees(start.0, start.1),
                end: z30_corner_degrees(end.0, end.1),
                off_ground: bridge.value(row) || tunnel.value(row),
            });
        }
        first_row += batch.num_rows();
    }
    ways.retain(|way, _| wanted.contains(way));
    Ok((ways, first_row))
}

fn square_junctions(
    dev4: &Dev4,
    square: Square,
    table: &crate::dev4::Table,
) -> Result<Junctions, String> {
    // The square's traffic signals and the vertices of its roundabouts (CNOSSOS-EU 2.2.5).
    let mut stops: Vec<((f64, f64), Junction)> = traffic_signals(dev4, square)?
        .into_iter()
        .map(|place| (place, Junction::TrafficLights))
        .collect();
    for batch in &table.batches {
        let i32s = |name| col(batch, name).map(|a| a.as_primitive::<Int32Type>());
        let junction = col(batch, "junction")?.as_primitive::<UInt8Type>();
        let ends = [
            (i32s("start_gx")?, i32s("start_gy")?),
            (i32s("end_gx")?, i32s("end_gy")?),
        ];
        for row in (0..batch.num_rows()).filter(|&row| junction.value(row) == ROUNDABOUT_CODE) {
            for (x, y) in ends {
                stops.push((
                    z30_corner_degrees(x.value(row), y.value(row)),
                    Junction::Roundabout,
                ));
            }
        }
    }
    let latitude = stops.first().map_or(0.0, |(place, _)| place.0);
    Ok(Junctions::new(latitude, stops))
}

struct RowContext<'a> {
    tables: &'a SourceTables,
    bus: Option<&'a BusRoutes>,
    building_traffic: Option<&'a BuildingTraffic>,
    copies: &'a std::collections::HashSet<usize>,
    held: &'a super::count_plausibility::HeldCounts,
    motorcycles: &'a LocalMotorcycles,
}

struct RowInputs<'a> {
    row_index: usize,
    osm_id: i64,
    row_ends: [i32; 4],
    class_code: u8,
    class_index: usize,
    speed_limit: u8,
    speed_taper: u8,
    surface_index: usize,
    lanes: u8,
    oneway: u8,
    junction: u8,
    built_up: u8,
    access: u8,
    bridge: bool,
    country: u16,
    name: &'a str,
    reference: &'a str,
}

struct RowTraffic {
    daily: [f64; 4],
    scheduled: [f64; 2],
    wired: [f64; 2],
    estimated_categories: u8,
    cross_section: f64,
    source_id: u16,
}

fn row_daily_traffic(ctx: &RowContext<'_>, row: &RowInputs<'_>) -> RowTraffic {
    // A counted row carries its run's count (`count_plausibility`); a row whose count or estimate
    // is not the road's takes its model, bounded by its lanes' capacity.
    let carried = ctx.held.of(row.row_index);
    let prior = carried.flows;
    let copy = ctx.copies.contains(&row.row_index);
    let implausible = ctx.held.implausible.contains(&row.row_index);
    let row_guessed = guessed(carried.source, carried.estimated) || copy || implausible;
    // Which categories are estimates: all of a copy's, none of its count its own.
    let estimated_categories = if copy || implausible {
        ALL_CATEGORIES_ESTIMATED
    } else {
        carried.estimated
    };
    let guess = if copy {
        Guess::Copy
    } else if implausible {
        Guess::Implausible
    } else if carried.source == PRIOR_SOURCE_ID {
        Guess::ClassPrior
    } else {
        Guess::Fallback
    };
    // A row closed to motor vehicles carries no guessed traffic (way 977414128 had 317 a day):
    // only what was counted on it and its buses.
    // A row closed to motor vehicles carries no guessed traffic (way 977414128 had 317 a
    // day): only what was counted on it and its buses.
    let closed = row_guessed && crate::traffic::CLOSED_ACCESS.contains(&row.access);
    let middle_z30 = (
        ((i64::from(row.row_ends[0]) + i64::from(row.row_ends[2])) / 2) as i32,
        ((i64::from(row.row_ends[1]) + i64::from(row.row_ends[3])) / 2) as i32,
    );
    // A Thai national highway's rows (motorway to tertiary and unclassified; links and
    // streets carrying its number are not the highway, nor a way carrying its count beside
    // it) take the department's traffic of the highway in the row's province: its
    // vehicle-km there over these rows' length.
    let highway = (row_guessed && !closed && !copy && matches!(row.class_index, 0..=4 | 9))
        .then(|| {
            let (lat, lon) = z30_corner_degrees(middle_z30.0, middle_z30.1);
            ctx.tables.regional_roads.reference_count(
                row.country.to_le_bytes(),
                row.reference,
                lat,
                lon,
            )
        })
        .flatten();
    let modelled = ctx
        .building_traffic
        .filter(|_| row_guessed && !closed)
        .and_then(|traffic| {
            traffic.total(
                &ctx.tables.road_models,
                row.row_index,
                (
                    row.class_code,
                    row.built_up,
                    row.oneway != 0,
                    ctx.bus.is_some_and(|bus| bus.serves(row.osm_id)),
                ),
                (middle_z30, row.country, guess),
                (thai_rural_road_ref(row.reference), row.lanes),
            )
        });
    let mut daily = match modelled {
        Some(total) => modelled_flows(ctx.tables, total, row.class_index, row.built_up),
        // A copy has no count of its own: where no model gives it one it carries none, its
        // main road beside it carrying the count.
        None if copy => [0.0; 4],
        None if implausible => prior,
        None => country_flows(
            ctx.tables,
            prior,
            row.class_index,
            row.built_up,
            row.country,
            carried.source,
            carried.observation_estimated,
        ),
    };
    // The department's mean is the traffic across both directions and its shares count
    // every category, motorcycles and buses among them; a one-way carriageway carries half.
    if let Some(&(_, _, mean, shares, _)) = highway {
        let total = mean * if row.oneway != 0 { 0.5 } else { 1.0 };
        daily = shares.map(|share| share * total);
    }
    // A US road whose vehicle types nobody counted (HPMS's national layer counts the total
    // only) carries its state's mix on its road group in its area (VM-4).
    let regional_mix =
        (copy || implausible || carried.observation_estimated == ALL_CATEGORIES_ESTIMATED)
            .then(|| {
                let (lat, lon) = z30_corner_degrees(middle_z30.0, middle_z30.1);
                ctx.tables.regional_roads.vehicle_shares(
                    row.country.to_le_bytes(),
                    lat,
                    lon,
                    row.class_index,
                    row.built_up,
                )
            })
            .flatten();
    if let Some(shares) = regional_mix {
        let total: f64 = daily.iter().sum();
        daily = shares.map(|share| share * total);
    }
    if closed {
        daily = [0.0; 4];
    }
    // A copy's or a rejected row's replacement is bounded as a count is, and an estimate over
    // its lanes cut to them: no lane carries more than the busiest counted lanes (an HOV
    // lane's model read 31,905 on one lane).
    if copy || implausible || ctx.held.capped.contains(&row.row_index) {
        let most = ctx.held.capacity(row.row_index);
        let total: f64 = daily.iter().sum();
        if total > most {
            daily = daily.map(|flow| flow * most / total);
        }
    }
    // Guessed traffic takes the motorcycles of the square's counted roads, else of the
    // country's fleet (dev4 put 2 % on Vietnam's and 15 % on Thailand's class priors).
    if row_guessed && highway.is_none() && regional_mix.is_none() {
        let share = ctx
            .motorcycles
            .share(ctx.tables, row.class_index, row.country)
            .unwrap_or_else(|| country_share(ctx.tables, row.country, row.class_index));
        daily = with_motorcycles(daily, share);
    }
    // Buses on an uncounted row: two-axle city buses medium, a third articulated heavy, the
    // trolleybuses among them alike.
    let mut scheduled = [0.0; 2];
    let mut wired = [0.0; 2];
    if let Some(bus) = ctx.bus.filter(|_| row_guessed && highway.is_none()) {
        let model = &ctx.tables.bus_model;
        let service = ctx.building_traffic.map_or(
            model.service_by_built_up[usize::from(row.built_up.min(2))],
            |traffic| traffic.bus_service(model, middle_z30),
        );
        let lines = bus.daily(model, row.osm_id, service);
        scheduled = [lines.buses * 2.0 / 3.0, lines.buses / 3.0 + lines.coaches];
        wired = [lines.trolleybuses * 2.0 / 3.0, lines.trolleybuses / 3.0];
        daily[1] += scheduled[0];
        daily[2] += scheduled[1];
    }
    let cross_section =
        ctx.held
            .cross_section(row.row_index, daily.iter().sum(), copy || implausible);
    let source_id = if let Some(highway) = highway {
        highway.4
    } else if modelled.is_some() {
        BUILDING_TRAFFIC_SOURCE_ID
    } else if copy || implausible {
        // Its buses alone, or its estimate bounded: no dataset counted what it carries.
        PRIOR_SOURCE_ID
    } else {
        carried.source
    };
    RowTraffic {
        daily,
        scheduled,
        wired,
        estimated_categories,
        cross_section,
        source_id,
    }
}

struct RowSpeeds {
    light: f64,
    heavy: f64,
    source: &'static str,
    posted: Option<u8>,
}

fn row_speeds(tables: &SourceTables, row: &RowInputs<'_>, fastest_legal: u8) -> RowSpeeds {
    // A posted value no main road is signed at is a typo, no sign.
    let sign = signed_speed(row.class_index, row.speed_limit, fastest_legal).unwrap_or(0);
    let (base_speed, base_source, posted) = match sign {
        DERESTRICTED_CODE => (DERESTRICTED_SPEED_KMH, "derestricted", None),
        0 if row.speed_taper > 0 => (f64::from(row.speed_taper), "graded_transition", None),
        0 => {
            let (speed, source) = default_speed(tables, row.class_index, row.country, row.built_up);
            (speed, source, None)
        }
        posted => (f64::from(posted), "osm_posted", Some(posted)),
    };
    // CNOSSOS-EU drives roundabouts at their legal speed and corrects the braking and
    // pulling away (2.2.5), where dev4 capped them at 30 km/h (-4.1 dB at 50). The law
    // wants the mean speed: on a rural single carriageway at a national limit free-flowing
    // cars drive below it.
    let rural_free_flow = free_flows_below_limit(
        row.class_index,
        row.built_up,
        row.oneway != 0,
        base_speed,
        f64::from(legal_speed(tables, row.class_index, row.country, 1)),
    );
    let (light, source) = if rural_free_flow {
        (base_speed * tables.rural_free_flow[0], "rural_free_flow")
    } else {
        (base_speed, base_source)
    };
    let heavy = heavy_speed(tables, base_speed, rural_free_flow, row.country);
    RowSpeeds {
        light,
        heavy,
        source,
        posted,
    }
}

fn row_attribute(
    tables: &SourceTables,
    temperature: &Temperature,
    row: &RowInputs<'_>,
    traffic: &RowTraffic,
    speeds: &RowSpeeds,
    slope: f64,
    stop: Option<(Junction, f64)>,
) -> Attribute {
    let (a, b) = (
        z30_corner_degrees(row.row_ends[0], row.row_ends[1]),
        z30_corner_degrees(row.row_ends[2], row.row_ends[3]),
    );
    let middle = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
    // CNOSSOS-EU 2.2.2: rolling noise at the place's yearly mean air temperature.
    let air_temperature_c = temperature.at(middle.0, middle.1);
    let road_surface = SURFACES
        .get(row.surface_index)
        .unwrap_or(&REFERENCE_SURFACE);
    // Each category's day, evening and night shares of its daily flow, by country and road
    // group: light vehicles and motorcycles, medium and heavy vehicles (lorries run more of
    // their day at night).
    let [light_shares, heavy_shares] =
        [false, true].map(|heavy| period_shares(tables, row.country, row.class_index, heavy));
    let shares = [
        light_shares,
        with_buses(tables, heavy_shares, traffic.daily[1], traffic.scheduled[0]),
        with_buses(tables, heavy_shares, traffic.daily[2], traffic.scheduled[1]),
        light_shares,
    ];
    let categories = [
        VehicleCategory::Light,
        VehicleCategory::Medium,
        VehicleCategory::Heavy,
        VehicleCategory::Motorcycle,
    ];
    // 2.2.4: a two-way flow is half uphill, half downhill; a one-way flow runs along the
    // way (1 tagged, 3 roundabout, 4 motorway) or against it (2, oneway=-1).
    let directions: &[(f64, f64)] = match row.oneway {
        0 => &[(0.5, 1.0), (0.5, -1.0)],
        2 => &[(1.0, -1.0)],
        _ => &[(1.0, 1.0)],
    };
    let electric = electric_shares(
        tables,
        electric_share(tables, row.country),
        (traffic.daily, &shares),
        traffic.wired,
    );
    let emission: [[f64; BANDS]; PERIODS] = std::array::from_fn(|period| {
        let flows: Vec<CategoryFlow> = directions
            .iter()
            .flat_map(|&(share, sign)| {
                (0..4).map(move |c| CategoryFlow {
                    vehicles_per_hour: share * traffic.daily[c] * shares[c][period]
                        / PERIOD_HOURS[period],
                    speed_kmh: match categories[c] {
                        VehicleCategory::Light | VehicleCategory::Motorcycle => speeds.light,
                        VehicleCategory::Medium | VehicleCategory::Heavy => speeds.heavy,
                    },
                    category: categories[c],
                    slope_percent: sign * slope,
                    junction: stop,
                    electric_share: electric[c][period],
                })
            })
            .collect();
        line_emission_db(&flows, (road_surface, air_temperature_c))
    });
    let lanes_used = if row.lanes == 0 {
        DEFAULT_LANES
    } else {
        row.lanes
    };
    let display = serde_json::json!([
        row.name,
        row.reference,
        CLASS_NAMES[row.class_index],
        (traffic.daily[0] * 10.0).round() / 10.0,
        (traffic.daily[1] * 10.0).round() / 10.0,
        (traffic.daily[2] * 10.0).round() / 10.0,
        (traffic.daily[3] * 10.0).round() / 10.0,
        traffic.estimated_categories,
        traffic.cross_section.round(),
        speeds.posted,
        speeds.light,
        speeds.source,
        SURFACE_NAMES
            .get(row.surface_index)
            .copied()
            .unwrap_or("asphalt"),
        (car_effect_db(road_surface, speeds.light) * 10.0).round() / 10.0,
        row.lanes,
        row.oneway != 0,
        row.bridge,
        traffic.source_id,
        road_period_shares(traffic.daily, &shares),
    ]);
    let key = if row.name.is_empty() && row.reference.is_empty() {
        group_key(&["road-way", &row.osm_id.to_string()])
    } else {
        group_key(&[
            "road",
            row.reference,
            row.name,
            CLASS_NAMES[row.class_index],
        ])
    };
    Attribute {
        layer: Layer::Road,
        height_m: ROAD_SOURCE_HEIGHT_M,
        ground_percent: 0,
        platform_half_width_m: f64::from(lanes_used) * PLATFORM_HALF_LANE_M + PLATFORM_SHOULDER_M,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: key,
        emission,
        display: fields(display),
    }
}

/// Converts the road rows of one dev4 square, or with `reach` only those reaching into another
/// square, the guessed traffic replaced by the building traffic under `traffic` when given and
/// the buses of `bus` added to it, a row on a bridge on its deck from `decks`; returns whether
/// the square's buildings are mapped (its building traffic modelled), which bounds its parking.
pub fn convert(
    (dev4, temperature, traffic, bus, tables): (
        &Dev4,
        &Temperature,
        Option<&std::path::Path>,
        Option<&BusRoutes>,
        &SourceTables,
    ),
    square: Square,
    reach: Option<Reach>,
    decks: &Decks,
    out: &mut Vec<Converted>,
) -> Result<bool, String> {
    let Some(table) = dev4.table(square, "roads.arrow")? else {
        return Ok(false);
    };
    for (key, value) in [
        ("grid", "z30"),
        ("roads_contract", "country_baked_v1"),
        ("road_traffic_contract", "1"),
    ] {
        require_stamp(&table, key, value)?;
    }
    let heights = SquareHeights::load(dev4, square)?;
    let junctions = square_junctions(dev4, square, &table)?;
    let building_traffic = match traffic {
        Some(dir) => BuildingTraffic::load(dir, square, &table)?,
        None => None,
    };
    let copies = copied_counts(&table)?;
    let held = held_counts(
        &table,
        building_traffic
            .as_ref()
            .map(|traffic| (traffic, &tables.road_models)),
        &copies,
    )?;
    let replaced: std::collections::HashSet<usize> =
        copies.union(&held.implausible).copied().collect();
    let motorcycles = local_motorcycles(&table, &replaced)?;
    let (mut ways, rows) = way_rows(&table, reach)?;
    let chains = chains(&mut ways);
    let slopes = row_slopes(&chains, &heights, rows);
    let row_stops = row_junctions(&chains, &junctions, rows);
    let fastest_legal = fastest_legal_kmh(&tables.legal_speeds);
    let ctx = RowContext {
        tables,
        bus,
        building_traffic: building_traffic.as_ref(),
        copies: &copies,
        held: &held,
        motorcycles: &motorcycles,
    };
    let mut first_row = 0;
    for batch in &table.batches {
        let batch_first_row = first_row;
        first_row += batch.num_rows();
        let i32s = |name| col(batch, name).map(|a| a.as_primitive::<Int32Type>());
        let u8s = |name| col(batch, name).map(|a| a.as_primitive::<UInt8Type>());
        let (start_x, start_y, end_x, end_y) = (
            i32s("start_gx")?,
            i32s("start_gy")?,
            i32s("end_gx")?,
            i32s("end_gy")?,
        );
        let (class, speed_limit, surface) = (
            u8s("road_class")?,
            u8s("speed_limit")?,
            u8s("surface_type")?,
        );
        // The graded-transition speed exists only where dev4's taper step ran; elsewhere none.
        let speed_taper = u8s("speed_taper").ok();
        let (lanes, oneway, junction, built_up) = (
            u8s("lanes")?,
            u8s("oneway")?,
            u8s("junction")?,
            u8s("built_up")?,
        );
        let access = u8s("access")?;
        let (tunnel, bridge) = (
            col(batch, "tunnel")?.as_boolean(),
            col(batch, "bridge")?.as_boolean(),
        );
        let (names, refs) = (
            col(batch, "name")?.as_string::<i32>(),
            col(batch, "ref")?.as_string::<i32>(),
        );
        let osm_id = col(batch, "osm_id")?.as_primitive::<Int64Type>();
        let country = col(batch, "country_iso")?.as_primitive::<UInt16Type>();
        for row in 0..batch.num_rows() {
            let row_ends = [start_x, start_y, end_x, end_y].map(|end| end.value(row));
            let start = z30_to_global(row_ends[0], row_ends[1]);
            let end = z30_to_global(row_ends[2], row_ends[3]);
            if !reach.is_none_or(|reach| reach.touches(start, end)) {
                continue;
            }
            let row_index = batch_first_row + row;
            // A row on a bridge stands on its deck and climbs with it (CNOSSOS-EU 2.2.4), where
            // the bare earth's slope would read the valley under it.
            let deck_m = bridge
                .value(row)
                .then(|| decks.roads.get(&row_ends).copied())
                .flatten();
            let slope = match deck_m {
                Some([from, to]) => {
                    let length = metres(
                        z30_corner_degrees(row_ends[0], row_ends[1]),
                        z30_corner_degrees(row_ends[2], row_ends[3]),
                    );
                    if length > 1.0 {
                        100.0 * (to - from) / length
                    } else {
                        0.0
                    }
                }
                None => slopes[row_index],
            };
            let class_code = class.value(row);
            let inputs = RowInputs {
                row_index,
                osm_id: osm_id.value(row),
                row_ends,
                class_code,
                class_index: usize::from(class_code).min(CLASS_NAMES.len() - 1),
                speed_limit: speed_limit.value(row),
                speed_taper: speed_taper.map_or(0, |taper| taper.value(row)),
                surface_index: usize::from(surface.value(row)),
                lanes: lanes.value(row),
                oneway: oneway.value(row),
                junction: junction.value(row),
                built_up: built_up.value(row),
                access: access.value(row),
                bridge: bridge.value(row),
                country: country.value(row),
                name: names.value(row),
                reference: refs.value(row),
            };
            let row_traffic = row_daily_traffic(&ctx, &inputs);
            if tunnel.value(row) || row_traffic.daily.iter().sum::<f64>() <= 0.0 || start == end {
                continue;
            }
            let speeds = row_speeds(tables, &inputs, fastest_legal);
            let stop = if inputs.junction == ROUNDABOUT_CODE {
                Some((Junction::Roundabout, 0.0))
            } else {
                row_stops[row_index]
            };
            let attribute = row_attribute(
                tables,
                temperature,
                &inputs,
                &row_traffic,
                &speeds,
                slope,
                stop,
            );
            for part in split_at_tile_edges(start, end) {
                out.push(Converted {
                    tile: part.tile,
                    ends: part.ends,
                    attribute: attribute.clone(),
                    deck_m: part.deck(deck_m),
                });
            }
        }
    }
    Ok(building_traffic.is_some())
}

#[cfg(test)]
#[path = "road_tests.rs"]
mod tests;
