//! A synthetic two-country network with hand-computed factors.
use super::*;
use crate::sources::rail_traffic::train_scales;
use physics::bands::PERIODS;

const OBSERVED: u16 = 100;
const GUESSED: u16 = 0;
/// A row: its length (km), run trains and TEN-T tier.
type Row = (f64, Trains, Tier);

/// A row's run trains a day, all in the day period: (passenger, its source), (freight, its source).
fn trains(
    (passenger, passenger_source): (f64, u16),
    (freight, freight_source): (f64, u16),
) -> Trains {
    let mut day = [0.0; PERIODS];
    day[0] = passenger;
    let mut freight_day = [0.0; PERIODS];
    freight_day[0] = freight;
    Trains {
        passenger: day,
        freight: freight_day,
        missing_calendar_estimate: [[0.0; PERIODS]; 2],
        status: [0, 0],
        source: [passenger_source, freight_source],
        on_passenger_route: false,
    }
}

/// Country AA lies on the TEN-T map: 10 km of corridor, 20 km of network line, 40 km off it and
/// 5 km of counted freight; BB has no TEN-T line.
fn network() -> [(Vec<Row>, NationalTrainKm); 2] {
    let aa = vec![
        (
            10.0,
            trains((20.0, OBSERVED), (10.0, GUESSED)),
            Tier::Corridor,
        ),
        (
            20.0,
            trains((40.0, GUESSED), (10.0, GUESSED)),
            Tier::Network,
        ),
        (40.0, trains((10.0, GUESSED), (10.0, GUESSED)), Tier::Off),
        (5.0, trains((0.0, OBSERVED), (8.0, OBSERVED)), Tier::Off),
    ];
    let bb = vec![
        (30.0, trains((10.0, GUESSED), (4.0, GUESSED)), Tier::Off),
        (10.0, trains((30.0, OBSERVED), (0.0, GUESSED)), Tier::Off),
    ];
    [
        (
            aa,
            NationalTrainKm {
                passenger_error: None,
                passenger: Some((2024, 1000.0)),
                freight: Some((2024, 1000.0)),
            },
        ),
        (
            bb,
            NationalTrainKm {
                passenger_error: None,
                passenger: Some((2024, 900.0)),
                freight: Some((2024, 60.0)),
            },
        ),
    ]
}

fn mapped(rows: &[Row]) -> MappedTrainKm {
    let mut sum = MappedTrainKm::default();
    for (length_km, trains, tier) in rows {
        sum.add(*length_km, trains, *tier);
    }
    sum
}

/// The sources' own scaling of every row, summed: (passenger, freight) train-km a day.
fn scaled_train_km(rows: &[Row], value: &TrainScales) -> (f64, f64) {
    rows.iter()
        .fold((0.0, 0.0), |(passenger, freight), (km, trains, tier)| {
            let [freight_scale, passenger_scale] = train_scales(
                Some(value),
                RailType::Rail,
                [trains.source[1], trains.source[0]],
                *tier,
                trains.on_passenger_route,
            );
            (
                passenger + trains.passenger.iter().sum::<f64>() * passenger_scale * km,
                freight + trains.freight.iter().sum::<f64>() * freight_scale * km,
            )
        })
}

/// AA: passenger observed 200, guessed 800 + 400; freight observed 40, guessed 400 off, 200 on the
/// network, 100 on the corridor. Freight (1000 - 40) / (0.5 * 400 + 2 * 200 + 4 * 100) = 0.96;
/// passengers (1000 - 200) / 1200. BB: freight 60 / 120 = 0.5 unweighted; passengers
/// (900 - 300) / 300 = 2 are never raised.
#[test]
fn two_countries_take_their_hand_computed_factors() {
    let [(aa, aa_national), (bb, bb_national)] = network();
    let aa_mapped = mapped(&aa);
    assert_eq!(aa_mapped.passenger, [200.0, 0.0, 1200.0]);
    assert_eq!(aa_mapped.freight_observed, 40.0);
    assert_eq!(aa_mapped.freight_guessed, [400.0, 200.0, 100.0]);
    let aa_value = fitted(&aa_mapped, &aa_national, TEN_T_FREIGHT_WEIGHTS);
    assert!((aa_value.scales[0] - 0.96).abs() < 1e-12);
    assert!((aa_value.scales[1] - 800.0 / 1200.0).abs() < 1e-12);
    assert_eq!(aa_value.tier_weights, TEN_T_FREIGHT_WEIGHTS);
    let bb_value = fitted(&mapped(&bb), &bb_national, [1.0; 3]);
    assert_eq!(bb_value.scales, [0.5, 1.0]);
    // Scaled as the sources scale them, AA runs its national train-km.
    let (passenger, freight) = scaled_train_km(&aa, &aa_value);
    assert!((passenger - 1000.0).abs() < 1e-9 && (freight - 1000.0).abs() < 1e-9);
}

/// Within the national total a corridor carries 8 times, and a network line 4 times, the guessed
/// freight of a line off the network with the same prior.
#[test]
fn the_ten_t_weights_move_freight_onto_the_corridors() {
    let [(aa, national), _] = network();
    let value = fitted(&mapped(&aa), &national, TEN_T_FREIGHT_WEIGHTS);
    let freight = |tier| {
        train_scales(
            Some(&value),
            RailType::Rail,
            [GUESSED, GUESSED],
            tier,
            false,
        )[0]
    };
    assert!((freight(Tier::Corridor) / freight(Tier::Off) - 8.0).abs() < 1e-12);
    assert!((freight(Tier::Network) / freight(Tier::Off) - 4.0).abs() < 1e-12);
    // Without a published goods total the guessed 700 stay, only moved between tiers.
    let unpublished = NationalTrainKm {
        passenger_error: None,
        freight: None,
        ..national
    };
    let kept = fitted(&mapped(&aa), &unpublished, TEN_T_FREIGHT_WEIGHTS);
    assert!((scaled_train_km(&aa, &kept).1 - 740.0).abs() < 1e-9);
}

/// The defaults never pass the national total: 400 guessed train-km beside 900 timetabled carry
/// what the national figure leaves, none where the timetables reach or pass it, where they
/// carried the middle of the timetables' error (45 at a national 900, 20 at 850) or, without a
/// measured error, all 400 on top of the total. Without timetables the national total sets
/// them. Counted freight above the goods total silences guessed freight.
#[test]
fn the_defaults_never_pass_the_national_total() {
    let mapped = MappedTrainKm {
        passenger: [900.0, 0.0, 400.0],
        freight_observed: 50.0,
        freight_guessed: [100.0, 0.0, 0.0],
    };
    let factors = |passenger: f64| {
        let national = NationalTrainKm {
            passenger_error: None,
            passenger: Some((2024, passenger)),
            freight: Some((2024, 40.0)),
        };
        fitted(&mapped, &national, [1.0; 3]).scales
    };
    assert_eq!(factors(800.0), [0.0, 0.0]);
    assert_eq!(factors(850.0)[1], 0.0);
    assert_eq!(factors(900.0)[1], 0.0);
    assert!((factors(909.0)[1] - 9.0 / 400.0).abs() < 1e-12);
    assert!((factors(1000.0)[1] - 0.25).abs() < 1e-12);
    let untimetabled = MappedTrainKm {
        passenger: [0.0, 0.0, 400.0],
        ..mapped
    };
    let national = NationalTrainKm {
        passenger_error: None,
        passenger: Some((2024, 100.0)),
        freight: None,
    };
    assert_eq!(fitted(&untimetabled, &national, [1.0; 3]).scales[1], 0.25);
}

/// The spread is the median deviation of the countries the timetables cover; a country run on
/// defaults or without a passenger total does not count.
#[test]
fn the_timetable_spread_is_measured_where_timetables_cover_the_country() {
    let country = |[observed, guessed]: [f64; 2], national: Option<f64>| {
        (
            MappedTrainKm {
                passenger: [observed, 0.5 * guessed, 0.5 * guessed],
                ..MappedTrainKm::default()
            },
            NationalTrainKm {
                passenger_error: None,
                passenger: national.map(|train_km| (2024, train_km)),
                freight: None,
            },
        )
    };
    let countries = [
        country([100.0, 10.0], Some(110.0)),
        country([50.0, 5.0], Some(40.0)),
        country([10.0, 90.0], Some(50.0)),
        country([200.0, 0.0], Some(190.0)),
        country([300.0, 0.0], None),
    ];
    let spread = timetable_spread(
        countries
            .iter()
            .map(|(mapped, national)| (mapped, national)),
    );
    assert_eq!(spread, Some((100.0_f64 / 110.0 - 1.0).abs()));
    assert_eq!(
        timetable_spread(countries[2..3].iter().map(|(m, n)| (m, n))),
        None
    );
}

/// A prepared square of heavy-rail rows apart from each other in `country`, each (length km,
/// passenger trains a day, passenger source, passenger matching).
fn prepared_rows(country: [u8; 2], rows: &[(f32, f64, u16, u8)]) -> Table {
    use arrow_array::{
        ArrayRef, BooleanArray, Float32Array, Float64Array, Int32Array, RecordBatch, StringArray,
        UInt8Array, UInt16Array,
    };
    use std::sync::Arc;
    let count = rows.len();
    let ys: Vec<i32> = (0..count as i32).map(|row| row * 1_000_000).collect();
    let zeros = || Arc::new(Float64Array::from(vec![0.0; count])) as ArrayRef;
    let column = |value: fn(&(f32, f64, u16, u8)) -> f64| {
        Arc::new(Float64Array::from_iter_values(rows.iter().map(value))) as ArrayRef
    };
    let batch = RecordBatch::try_from_iter([
        (
            "start_gx",
            Arc::new(Int32Array::from(vec![0; count])) as ArrayRef,
        ),
        ("start_gy", Arc::new(Int32Array::from(ys.clone()))),
        ("end_gx", Arc::new(Int32Array::from(vec![100_000; count]))),
        ("end_gy", Arc::new(Int32Array::from(ys))),
        (
            "length_m",
            Arc::new(Float32Array::from_iter_values(
                rows.iter().map(|row| row.0 * 1000.0),
            )),
        ),
        ("rail_type", Arc::new(UInt8Array::from(vec![0; count]))),
        (
            "country_iso",
            Arc::new(UInt16Array::from(vec![u16::from_le_bytes(country); count])),
        ),
        (
            "passenger_status",
            Arc::new(UInt8Array::from(vec![1; count])),
        ),
        ("freight_status", Arc::new(UInt8Array::from(vec![2; count]))),
        (
            "passenger_source_id",
            Arc::new(UInt16Array::from_iter_values(rows.iter().map(|row| row.2))),
        ),
        (
            "freight_source_id",
            Arc::new(UInt16Array::from(vec![GUESSED; count])),
        ),
        (
            "passenger_matching",
            Arc::new(UInt8Array::from_iter_values(rows.iter().map(|row| row.3))),
        ),
        ("trains_passenger_day", column(|row| row.1)),
        ("trains_passenger_evening", zeros()),
        ("trains_passenger_night", zeros()),
        ("trains_freight_day", zeros()),
        ("trains_freight_evening", zeros()),
        ("trains_freight_night", zeros()),
        ("maxspeed", Arc::new(UInt16Array::from(vec![160; count]))),
        (
            "highspeed",
            Arc::new(BooleanArray::from(vec![false; count])),
        ),
        ("name", Arc::new(StringArray::from(vec![""; count]))),
        ("ref", Arc::new(StringArray::from(vec![""; count]))),
        ("traffic_mode", Arc::new(UInt8Array::from(vec![0; count]))),
    ])
    .unwrap();
    Table {
        metadata: [
            ("grid", "z30"),
            ("railways_contract", "country_baked_v1"),
            ("rail_traffic_contract", "1"),
        ]
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .into(),
        batches: vec![batch],
    }
}

/// Each row's passenger train-km a day as the sources emit them, after the factors fitted on the
/// rows against a national `passenger` total.
fn emitted_passenger_train_km(
    country: [u8; 2],
    rows: &[(f32, f64, u16, u8)],
    passenger: f64,
) -> Vec<f64> {
    let national = NationalTrainKm {
        passenger_error: None,
        passenger: Some((2024, passenger)),
        freight: None,
    };
    emitted_with(country, rows, &national)
}

/// Each row's passenger train-km a day as the sources emit them after the fit against `national`.
fn emitted_with(
    country: [u8; 2],
    rows: &[(f32, f64, u16, u8)],
    national: &NationalTrainKm,
) -> Vec<f64> {
    use crate::source_tables::{CountryTable, SourceTables};
    use physics::emission::rail::FreightRegion;
    let table = prepared_rows(country, rows);
    let mapped = table_train_km(&table, &FreightNetwork::default()).unwrap()[&country];
    let value = fitted(&mapped, national, [1.0; 3]);
    let code = String::from_utf8_lossy(&country).into_owned();
    let tables = SourceTables {
        train_scales: CountryTable::fixture(
            &json!([{"country": code, "value": {"scales": value.scales,
                "passenger_on_routes": value.passenger_on_routes, "tier_weights": value.tier_weights}}])
            .to_string(),
        ),
        ..SourceTables::fixture_owned()
    };
    run_trains(&table, &vec![true; rows.len()])
        .unwrap()
        .iter()
        .zip(rows)
        .map(|(trains, (length_km, ..))| {
            let (passenger, _, _) = trains.scaled(
                &tables,
                RailType::Rail,
                country,
                Tier::Off,
                FreightRegion::Europe,
            );
            passenger.iter().sum::<f64>() * f64::from(*length_km)
        })
        .collect()
}

/// Where the timetables run most of the national total, a guessed line a passenger route of the
/// map runs on keeps its default and the lines on none carry the rest: 3,000 timetabled
/// train-km, 300 guessed on a route and 400 on none against a national 3,500 leave 500, the
/// routed 300 and the others 200, where every guessed line carried 5/7 of its default.
#[test]
fn a_guessed_line_on_a_passenger_route_keeps_its_default() {
    use crate::railways::encode::MATCHING_PASSENGER_ROUTE;
    let rows = [
        (30.0, 100.0, OBSERVED, 0),
        (3.0, 100.0, GUESSED, MATCHING_PASSENGER_ROUTE),
        (4.0, 100.0, GUESSED, 0),
    ];
    let emitted = emitted_passenger_train_km(*b"FR", &rows, 3500.0);
    assert_eq!(emitted[..2], [3000.0, 300.0]);
    assert!((emitted[2] - 200.0).abs() < 1e-9, "{emitted:?}");
}

/// The defaults never pass what the timetables leave of the national total. Without timetables
/// (Romania's 2024 network) the routes tell little and every guessed line takes one factor, so no
/// line goes silent: 300 routed and 400 unrouted against a national 200 carry 200/700 each, where
/// the unrouted carried none and the routed 300. With timetables, routed defaults past the
/// remainder are scaled down to it: 900 timetabled, 300 routed and 400 unrouted against 1,150
/// leave 250, all to the routed lines.
#[test]
fn the_defaults_take_the_national_total_where_timetables_leave_it() {
    use crate::railways::encode::MATCHING_PASSENGER_ROUTE;
    let defaults = [
        (3.0, 100.0, GUESSED, MATCHING_PASSENGER_ROUTE),
        (4.0, 100.0, GUESSED, 0),
    ];
    let untimetabled = emitted_passenger_train_km(*b"RO", &defaults, 200.0);
    assert!(
        (untimetabled[0] - 300.0 * 2.0 / 7.0).abs() < 1e-9,
        "{untimetabled:?}"
    );
    assert!(
        (untimetabled[1] - 400.0 * 2.0 / 7.0).abs() < 1e-9,
        "{untimetabled:?}"
    );
    let timetabled = [(9.0, 100.0, OBSERVED, 0), defaults[0], defaults[1]];
    let emitted = emitted_passenger_train_km(*b"FR", &timetabled, 1150.0);
    assert!(
        (emitted[1] - 250.0).abs() < 1e-9 && emitted[2] == 0.0,
        "{emitted:?}"
    );
}

/// Eurostat's passenger train-km (thousands a year) of one country, FR, by year, in JSON-stat.
fn eurostat_passenger_series(series: &[(i32, f64)]) -> serde_json::Value {
    let years: serde_json::Map<String, serde_json::Value> = series
        .iter()
        .enumerate()
        .map(|(index, (year, _))| (year.to_string(), json!(index)))
        .collect();
    let values: serde_json::Map<String, serde_json::Value> = series
        .iter()
        .enumerate()
        .map(|(index, (_, value))| ((2 * series.len() + index).to_string(), json!(value)))
        .collect();
    json!({"id": ["freq", "unit", "train", "geo", "time"], "size": [1, 1, 3, 1, series.len()],
        "dimension": {"freq": {"category": {"index": {"A": 0}}},
            "unit": {"category": {"index": {"THS_TRKM": 0}}},
            "train": {"category": {"index": {"TOTAL": 0, "TRN_GD": 1, "TRN_PAS": 2}}},
            "geo": {"category": {"index": {"FR": 0}}},
            "time": {"category": {"index": years}}},
        "value": values})
}

/// Where the timetables pass the national total, a line on a passenger route of the map keeps its
/// default within the national figure's own error: the series changed 3 % in 2017, 4 % in 2018,
/// 1 % in 2019 and 2 % in 2024 (a change from or to 2020-2022 aside), a median of 2.5 % of the
/// 1,000 train-km a day of 2024; against 1,050 timetabled, the routed line keeps its 20 and the line
/// on no route carries none, where the routed line carried none too.
#[test]
fn a_line_on_a_passenger_route_keeps_a_default_within_the_national_figures_error() {
    use crate::railways::encode::MATCHING_PASSENGER_ROUTE;
    let y2024 = 366.0;
    let y2023 = y2024 / 1.02;
    let y2022 = y2023 / 1.03;
    // 2023's change is from 2022, a pandemic year: it does not count.
    let y2019 = 350.0;
    let series = [
        (2016, y2019 / 1.01 / 1.04 / 1.03),
        (2017, y2019 / 1.01 / 1.04),
        (2018, y2019 / 1.01),
        (2019, y2019),
        (2020, 250.0),
        (2021, 300.0),
        (2022, y2022 * 0.9),
        (2023, y2023),
        (2024, y2024),
    ];
    let national =
        from_eurostat(&eurostat_passenger_series(&series), 2017..=2024, 2024).unwrap()[b"FR"];
    let rows = [
        (10.5, 100.0, OBSERVED, 0),
        (0.2, 100.0, GUESSED, MATCHING_PASSENGER_ROUTE),
        (0.3, 100.0, GUESSED, 0),
    ];
    let emitted = emitted_with(*b"FR", &rows, &national);
    assert!((emitted[1] - 20.0).abs() < 1e-6, "{emitted:?}");
    assert_eq!(emitted[2], 0.0, "{emitted:?}");
}

/// A square of two 1 km heavy-rail rows, 10 guessed freight trains a day on each: an ordinary line
/// and a line posted 300 km/h, mapped passenger-only by its speed. The sources emit the first row's
/// freight only, so the fit counts 10 train-km a day, not 20: against a national 10 the factor is 1,
/// where counting the high-speed row made it 0.5.
#[test]
fn the_fit_counts_only_the_guessed_freight_the_sources_emit() {
    use arrow_array::{
        ArrayRef, BooleanArray, Float32Array, Float64Array, Int32Array, RecordBatch, StringArray,
        UInt8Array, UInt16Array,
    };
    use std::sync::Arc;
    let rows: [(u16, bool, &str, i32); 2] = [(160, false, "", 0), (300, true, "LGV", 50_000)];
    let u8s = |value: u8| Arc::new(UInt8Array::from(vec![value; 2])) as ArrayRef;
    let u16s = |value: u16| Arc::new(UInt16Array::from(vec![value; 2])) as ArrayRef;
    let f64s = |value: f64| Arc::new(Float64Array::from(vec![value; 2])) as ArrayRef;
    let starts: Vec<i32> = rows.iter().map(|row| row.3).collect();
    let batch = RecordBatch::try_from_iter([
        (
            "start_gx",
            Arc::new(Int32Array::from(starts.clone())) as ArrayRef,
        ),
        ("start_gy", Arc::new(Int32Array::from(vec![0; 2]))),
        (
            "end_gx",
            Arc::new(Int32Array::from(
                starts.iter().map(|x| x + 20_000).collect::<Vec<_>>(),
            )),
        ),
        ("end_gy", Arc::new(Int32Array::from(vec![0; 2]))),
        ("length_m", Arc::new(Float32Array::from(vec![1000.0; 2]))),
        ("rail_type", u8s(0)),
        ("country_iso", u16s(u16::from_le_bytes(*b"DE"))),
        ("passenger_status", u8s(0)),
        ("freight_status", u8s(0)),
        ("passenger_source_id", u16s(GUESSED)),
        ("freight_source_id", u16s(GUESSED)),
        ("trains_passenger_day", f64s(0.0)),
        ("trains_passenger_evening", f64s(0.0)),
        ("trains_passenger_night", f64s(0.0)),
        ("trains_freight_day", f64s(10.0)),
        ("trains_freight_evening", f64s(0.0)),
        ("trains_freight_night", f64s(0.0)),
        (
            "maxspeed",
            Arc::new(UInt16Array::from_iter_values(rows.map(|row| row.0))),
        ),
        (
            "highspeed",
            Arc::new(BooleanArray::from(rows.map(|row| row.1).to_vec())),
        ),
        (
            "name",
            Arc::new(StringArray::from(rows.map(|row| row.2).to_vec())),
        ),
        ("ref", Arc::new(StringArray::from(vec![""; 2]))),
        ("traffic_mode", u8s(0)),
        ("passenger_matching", u8s(0)),
    ])
    .unwrap();
    let table = Table {
        metadata: [
            ("grid", "z30"),
            ("railways_contract", "country_baked_v1"),
            ("rail_traffic_contract", "1"),
        ]
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .into(),
        batches: vec![batch],
    };
    let countries = table_train_km(&table, &FreightNetwork::default()).unwrap();
    let mapped = countries[b"DE"];
    assert_eq!(mapped.freight_guessed.iter().sum::<f64>(), 10.0);
    let national = NationalTrainKm {
        passenger_error: None,
        passenger: None,
        freight: Some((2024, 10.0)),
    };
    assert_eq!(fitted(&mapped, &national, [1.0; 3]).scales[0], 1.0);
}

/// A missing year takes the nearest earlier published year within the manifest's interval, recorded
/// with its year in the samples; a country with no published value in the interval is unmeasured
/// and omitted from the table even when the TEN-T network covers it, never given a silent 1.0 row.
#[test]
fn missing_year_takes_nearest_earlier_vintage_and_unmeasured_country_is_omitted() {
    use arrow_array::{
        ArrayRef, BooleanArray, Float32Array, Float64Array, Int32Array, RecordBatch, StringArray,
        UInt8Array, UInt16Array,
    };
    use arrow_ipc::writer::FileWriter;
    use arrow_schema::Schema;
    use serde_json::json;
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sources = root.join("2024");
    let square_dir = sources.join("prepared/z9/0/0");
    std::fs::create_dir_all(&square_dir).unwrap();

    let u8s = |value: u8| Arc::new(UInt8Array::from(vec![value; 2])) as ArrayRef;
    let u16s = |value: u16| Arc::new(UInt16Array::from(vec![value; 2])) as ArrayRef;
    let f64s = |value: f64| Arc::new(Float64Array::from(vec![value; 2])) as ArrayRef;
    let batch = RecordBatch::try_from_iter([
        (
            "start_gx",
            Arc::new(Int32Array::from(vec![0, 0])) as ArrayRef,
        ),
        ("start_gy", Arc::new(Int32Array::from(vec![0, 10_000]))),
        ("end_gx", Arc::new(Int32Array::from(vec![20_000, 20_000]))),
        ("end_gy", Arc::new(Int32Array::from(vec![0, 10_000]))),
        ("length_m", Arc::new(Float32Array::from(vec![1000.0; 2]))),
        ("rail_type", u8s(0)),
        (
            "country_iso",
            Arc::new(UInt16Array::from(vec![
                u16::from_le_bytes(*b"PL"),
                u16::from_le_bytes(*b"BE"),
            ])),
        ),
        ("passenger_status", u8s(0)),
        ("freight_status", u8s(0)),
        ("passenger_source_id", u16s(GUESSED)),
        ("freight_source_id", u16s(GUESSED)),
        ("trains_passenger_day", f64s(20.0)),
        ("trains_passenger_evening", f64s(0.0)),
        ("trains_passenger_night", f64s(0.0)),
        ("trains_freight_day", f64s(10.0)),
        ("trains_freight_evening", f64s(0.0)),
        ("trains_freight_night", f64s(0.0)),
        ("maxspeed", u16s(120)),
        ("highspeed", Arc::new(BooleanArray::from(vec![false; 2]))),
        ("name", Arc::new(StringArray::from(vec![""; 2]))),
        ("ref", Arc::new(StringArray::from(vec![""; 2]))),
        ("traffic_mode", u8s(0)),
        ("passenger_matching", u8s(0)),
    ])
    .unwrap();
    let schema = Schema::new_with_metadata(
        batch.schema().fields().clone(),
        [
            ("grid", "z30"),
            ("railways_contract", "country_baked_v1"),
            ("rail_traffic_contract", "1"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    let file = std::fs::File::create(square_dir.join("railways.arrow")).unwrap();
    let mut writer = FileWriter::try_new(file, &schema).unwrap();
    writer
        .write(&batch.with_schema(Arc::new(schema)).unwrap())
        .unwrap();
    writer.finish().unwrap();

    // Both PL and BE lie on the TEN-T network; BE has only a 2011 figure outside 2014..=2024.
    std::fs::write(
        sources.join("tent"),
        "1 PL 0 0 20000 0\n1 BE 0 10000 20000 10000\n",
    )
    .unwrap();
    let index = |codes: &[&str]| {
        serde_json::Value::Object(
            codes
                .iter()
                .enumerate()
                .map(|(i, code)| (code.to_string(), json!(i)))
                .collect(),
        )
    };
    let mut values = serde_json::Map::new();
    let mut put = |train: usize, geo: usize, year: usize, value: f64| {
        values.insert(((train * 2 + geo) * 4 + year).to_string(), json!(value));
    };
    // PL (geo 0): 2014 passenger 7.300 (20/day), 2017 passenger 3.650 (10/day), 2024 freight 3.660 (10/day).
    put(2, 0, 1, 7.300);
    put(2, 0, 2, 3.650);
    put(1, 0, 3, 3.660);
    // BE (geo 1): 2011 passenger and freight only (outside 2014..=2024).
    put(2, 1, 0, 3.650);
    put(1, 1, 0, 3.650);
    std::fs::write(
        sources.join("rail-kilometres"),
        serde_json::to_vec(&json!({
            "id": ["freq", "unit", "train", "geo", "time"],
            "size": [1, 1, 3, 2, 4],
            "dimension": {
                "freq": {"category": {"index": index(&["A"])}},
                "unit": {"category": {"index": index(&["THS_TRKM"])}},
                "train": {"category": {"index": index(&["TOTAL", "TRN_GD", "TRN_PAS"])}},
                "geo": {"category": {"index": index(&["PL", "BE"])}},
                "time": {"category": {"index": index(&["2011", "2014", "2017", "2024"])}},
            },
            "value": values,
        }))
        .unwrap(),
    )
    .unwrap();

    let manifest_path = root.join("2024.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_vec(&json!({
            "year": "2024",
            "as_of": "2025-01-01",
            "built": false,
            "flows": {"start": "2024-01-01", "end": "2025-01-01"},
            "inputs": [
                {"id": "prepared", "kind": "prepared", "region": "world", "publisher": "Quiet Map",
                 "url": "https://quietmap.org/about/data-preparation", "observed": {"start": "2024", "end": "2024"},
                 "published": null, "licence": "MIT", "public_ok": true, "depends_on": [], "description": "Prepared."},
                {"id": "tent", "kind": "tent", "region": "world", "publisher": "EC",
                 "url": "https://example.org/tent", "observed": {"start": "2017", "end": "2017"},
                 "published": null, "licence": "CC BY 4.0", "public_ok": true, "depends_on": [], "description": "TEN-T."},
                {"id": "rail-kilometres", "kind": "model-observations", "region": "world", "publisher": "Eurostat",
                 "url": "https://example.org/eurostat", "observed": {"start": "2014", "end": "2024"},
                 "published": null, "licence": "CC BY 4.0", "public_ok": true, "depends_on": [], "description": "Train-km."},
                {"id": "train-kilometres-eurostat", "kind": "train-scales", "region": "world", "publisher": "Quiet Map",
                 "url": "https://quietmap.org/about/data-preparation", "observed": {"start": "2014", "end": "2024"},
                 "published": null, "licence": "MIT", "public_ok": true,
                 "depends_on": ["rail-kilometres", "prepared", "tent"], "description": "Fitted scales."}
            ],
            "unavailable": []
        }))
        .unwrap(),
    )
    .unwrap();

    let inputs = crate::year::YearInputs::read(&manifest_path, root).unwrap();
    let output = root.join("train-scales.json");
    fit(&inputs, &output).unwrap();

    let table: Value = serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
    let rows = table["rows"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        2,
        "only PL and the world fallback row: {rows:?}"
    );
    assert_eq!(rows[0]["country"], "PL");
    assert!((rows[0]["value"]["scales"][1].as_f64().unwrap() - 0.5).abs() < 1e-12);

    let samples: Value =
        serde_json::from_slice(&std::fs::read(output.with_extension("samples.json")).unwrap())
            .unwrap();
    let countries = samples["countries"].as_array().unwrap();
    let pl = countries.iter().find(|c| c["country"] == "PL").unwrap();
    let be = countries.iter().find(|c| c["country"] == "BE").unwrap();
    assert_eq!(pl["national"]["passenger"][0], 2017);
    assert!((pl["national"]["passenger"][1].as_f64().unwrap() - 10.0).abs() < 1e-12);
    assert_eq!(pl["national"]["freight"][0], 2024);
    assert_eq!(
        be["national"],
        json!({"passenger": null, "freight": null, "passenger_error": null})
    );
}

/// Regression for joined passenger-only (`traffic_mode == 1`) segments, observed freight on
/// passenger-only rows, and conventional connectors joined to high-speed-vetoed rows at the
/// national train-scale fit input.
#[test]
fn joined_passenger_only_segment_does_not_inflate_fitted_freight_scale() {
    use arrow_array::{
        ArrayRef, BooleanArray, Float32Array, Float64Array, Int32Array, RecordBatch, StringArray,
        UInt8Array, UInt16Array,
    };
    use std::sync::Arc;

    // Rows 0-1 (DE): 1 km mode=1 joined to 2 km mode=0 (10 guessed freight, 40 pax).
    // Row 2 (DE):    1 km mode=1 with observed freight (8 freight, source 100).
    // Rows 3-4 (AT): 2 km 300 km/h mode=0 (0 freight) joined to 1 km 80 km/h mode=0 (20 guessed).
    let batch = RecordBatch::try_from_iter([
        (
            "start_gx",
            Arc::new(Int32Array::from(vec![0, 10_000, 50_000, 80_000, 100_000])) as ArrayRef,
        ),
        ("start_gy", Arc::new(Int32Array::from(vec![0; 5]))),
        (
            "end_gx",
            Arc::new(Int32Array::from(vec![
                10_000, 30_000, 60_000, 100_000, 110_000,
            ])),
        ),
        ("end_gy", Arc::new(Int32Array::from(vec![0; 5]))),
        (
            "length_m",
            Arc::new(Float32Array::from(vec![
                1000.0, 2000.0, 1000.0, 2000.0, 1000.0,
            ])),
        ),
        ("rail_type", Arc::new(UInt8Array::from(vec![0u8; 5]))),
        (
            "country_iso",
            Arc::new(UInt16Array::from(vec![
                u16::from_le_bytes(*b"DE"),
                u16::from_le_bytes(*b"DE"),
                u16::from_le_bytes(*b"DE"),
                u16::from_le_bytes(*b"AT"),
                u16::from_le_bytes(*b"AT"),
            ])),
        ),
        ("passenger_status", Arc::new(UInt8Array::from(vec![2u8; 5]))),
        ("freight_status", Arc::new(UInt8Array::from(vec![2u8; 5]))),
        (
            "passenger_source_id",
            Arc::new(UInt16Array::from(vec![GUESSED; 5])),
        ),
        (
            "freight_source_id",
            Arc::new(UInt16Array::from(vec![
                GUESSED, GUESSED, OBSERVED, GUESSED, GUESSED,
            ])),
        ),
        (
            "trains_passenger_day",
            Arc::new(Float64Array::from(vec![0.0, 40.0, 20.0, 60.0, 10.0])),
        ),
        (
            "trains_passenger_evening",
            Arc::new(Float64Array::from(vec![0.0; 5])),
        ),
        (
            "trains_passenger_night",
            Arc::new(Float64Array::from(vec![0.0; 5])),
        ),
        (
            "trains_freight_day",
            Arc::new(Float64Array::from(vec![0.0, 10.0, 8.0, 0.0, 20.0])),
        ),
        (
            "trains_freight_evening",
            Arc::new(Float64Array::from(vec![0.0; 5])),
        ),
        (
            "trains_freight_night",
            Arc::new(Float64Array::from(vec![0.0; 5])),
        ),
        (
            "maxspeed",
            Arc::new(UInt16Array::from(vec![160, 160, 160, 300, 80])),
        ),
        (
            "highspeed",
            Arc::new(BooleanArray::from(vec![false, false, false, true, false])),
        ),
        (
            "name",
            Arc::new(StringArray::from(vec!["", "", "", "HSL", ""])),
        ),
        ("ref", Arc::new(StringArray::from(vec![""; 5]))),
        (
            "traffic_mode",
            Arc::new(UInt8Array::from(vec![1, 0, 1, 0, 0])),
        ),
        (
            "passenger_matching",
            Arc::new(UInt8Array::from(vec![0u8; 5])),
        ),
    ])
    .unwrap();
    let table = Table {
        metadata: [
            ("grid", "z30"),
            ("railways_contract", "country_baked_v1"),
            ("rail_traffic_contract", "1"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .into(),
        batches: vec![batch],
    };

    let countries = table_train_km(&table, &FreightNetwork::default()).unwrap();
    let de = countries[b"DE"];
    // Mode=1 row takes run's 40 pax (140 total) and 0 guessed freight (only the 2 km mode=0
    // counts -> 20.0, not 30.0); the observed-freight mode=1 row keeps its 8.0 observed train-km.
    assert_eq!(de.passenger[2], 140.0);
    assert_eq!(de.freight_guessed.iter().sum::<f64>(), 20.0);
    assert_eq!(de.freight_observed, 8.0);
    let national = NationalTrainKm {
        passenger_error: None,
        passenger: None,
        freight: Some((2024, 28.0)),
    };
    assert_eq!(fitted(&de, &national, [1.0; 3]).scales[0], 1.0);

    // Conventional 80 km/h connector joined to 300 km/h mode=0 keeps its 20.0 guessed freight.
    let at = countries[b"AT"];
    assert_eq!(at.freight_guessed.iter().sum::<f64>(), 20.0);
}
