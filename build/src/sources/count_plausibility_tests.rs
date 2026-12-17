//! Tests for `count_plausibility`.

use super::*;
use arrow_array::{ArrayRef, RecordBatch};
use arrow_schema::{DataType, Field, Schema};
use std::collections::HashMap;
use std::sync::Arc;

type TestRow = ([(i32, i32); 2], u8, u8, u8, u8, u16, f64);

fn road_table(rows: &[TestRow], measured: Option<ArrayRef>, located: Option<ArrayRef>) -> Table {
    let mut fields = vec![
        Field::new("start_gx", DataType::Int32, false),
        Field::new("start_gy", DataType::Int32, false),
        Field::new("end_gx", DataType::Int32, false),
        Field::new("end_gy", DataType::Int32, false),
        Field::new("road_class", DataType::UInt8, false),
        Field::new("oneway", DataType::UInt8, false),
        Field::new("lanes", DataType::UInt8, false),
        Field::new("built_up", DataType::UInt8, false),
        Field::new("traffic_estimated", DataType::UInt8, false),
        Field::new("aadt_light", DataType::Float64, false),
        Field::new("aadt_medium", DataType::Float64, false),
        Field::new("aadt_heavy", DataType::Float64, false),
        Field::new("aadt_moto", DataType::Float64, false),
        Field::new("cross_section_aadt", DataType::Float64, false),
        Field::new("source_id", DataType::UInt16, false),
        Field::new("length_m", DataType::Float32, false),
        Field::new("tunnel", DataType::Boolean, false),
    ];
    let mut columns: Vec<ArrayRef> = vec![
        Arc::new(Int32Array::from_iter_values(rows.iter().map(|r| r.0[0].0))),
        Arc::new(Int32Array::from_iter_values(rows.iter().map(|r| r.0[0].1))),
        Arc::new(Int32Array::from_iter_values(rows.iter().map(|r| r.0[1].0))),
        Arc::new(Int32Array::from_iter_values(rows.iter().map(|r| r.0[1].1))),
        Arc::new(UInt8Array::from_iter_values(rows.iter().map(|r| r.1))),
        Arc::new(UInt8Array::from_iter_values(rows.iter().map(|r| r.2))),
        Arc::new(UInt8Array::from_iter_values(rows.iter().map(|r| r.3))),
        Arc::new(UInt8Array::from_iter_values(rows.iter().map(|r| r.4))),
        Arc::new(UInt8Array::from_iter_values(rows.iter().map(|_| 15u8))),
        Arc::new(Float64Array::from_iter_values(rows.iter().map(|r| r.6))),
        Arc::new(Float64Array::from_iter_values(rows.iter().map(|_| 0.0))),
        Arc::new(Float64Array::from_iter_values(rows.iter().map(|_| 0.0))),
        Arc::new(Float64Array::from_iter_values(rows.iter().map(|_| 0.0))),
        Arc::new(Float64Array::from_iter_values(rows.iter().map(|r| r.6))),
        Arc::new(UInt16Array::from_iter_values(rows.iter().map(|r| r.5))),
        Arc::new(Float32Array::from_iter_values(rows.iter().map(|_| 100.0))),
        Arc::new(BooleanArray::from_iter(rows.iter().map(|_| Some(false)))),
    ];
    for (name, opt) in [
        ("traffic_observation_measured", measured),
        ("traffic_observation_located", located),
    ] {
        if let Some(array) = opt {
            fields.push(Field::new(name, array.data_type().clone(), true));
            columns.push(array);
        }
    }
    Table {
        metadata: HashMap::new(),
        batches: vec![RecordBatch::try_new(Arc::new(Schema::new(fields)), columns).unwrap()],
    }
}

#[test]
fn no_lane_carries_more_than_the_busiest_counted_lanes() {
    let at = |v, ow, ln| disposition(Traffic::Count, false, v, (1, ow, ln, 1), || None);
    assert_eq!(at(70_000.0, false, 2), Disposition::Replace);
    assert_eq!(at(35_000.0, false, 0), Disposition::Replace);
    assert_eq!(at(15_000.0, false, 0), Disposition::Keep);
    assert_eq!(at(80_000.0, true, 1), Disposition::Replace);
    assert_eq!(at(287_789.0, false, 1), Disposition::Replace);
    assert_eq!(at(80_000.0, true, 3), Disposition::Keep);
    assert_eq!(at(70_000.0, true, 0), Disposition::Keep);
    assert_eq!(at(80_000.0, true, 0), Disposition::Replace);
    assert_eq!(
        disposition(Traffic::Estimate, true, 70_000.0, (1, false, 2, 1), || {
            Some(5_000.0)
        }),
        Disposition::Cap
    );
    assert_eq!(
        disposition(Traffic::Estimate, false, 70_000.0, (1, false, 2, 1), || {
            Some(5_000.0)
        }),
        Disposition::Replace
    );
    assert_eq!(
        disposition(Traffic::Other, false, 287_789.0, (1, false, 1, 1), || None),
        Disposition::Keep
    );
}

#[test]
fn a_count_far_under_the_model_and_an_estimate_under_the_band_take_the_model() {
    let warsaw = (2, true, 3, 2);
    assert_eq!(
        disposition(Traffic::Count, false, 32.0, warsaw, || Some(16_964.0)),
        Disposition::Replace
    );
    assert_eq!(
        disposition(Traffic::Count, false, 569.0, (0, true, 2, 1), || Some(
            15_600.0
        )),
        Disposition::Keep
    );
    assert_eq!(
        disposition(Traffic::Estimate, false, 7_346.0, (0, true, 3, 2), || Some(
            54_610.0
        )),
        Disposition::Replace
    );
    assert_eq!(
        disposition(Traffic::Estimate, false, 1_000.0, (0, true, 2, 1), || Some(
            12_816.0
        )),
        Disposition::Replace
    );
    assert_eq!(
        disposition(Traffic::Estimate, true, 25_000.0, (1, false, 0, 1), || {
            Some(5_000.0)
        }),
        Disposition::Keep
    );
    assert_eq!(
        disposition(Traffic::Count, false, 32.0, warsaw, || None),
        Disposition::Keep
    );
    assert_eq!(
        disposition(Traffic::Estimate, false, 100.0, (4, false, 2, 2), || Some(
            5_000.0
        )),
        Disposition::Keep
    );
}

/// Annual trees with measured + located metadata: located stations (`1102`) and located link
/// estimates (`21`, `1041`) stay `Count`; unlocated unmeasured route medians (`1097`, `9392`)
/// face the estimate band and replace over capacity; `guessed` class fallbacks (`9865`) cap.
#[test]
fn annual_measured_and_located_metadata_decides_count_vs_estimate() {
    let rows = [
        ([(0, 0), (10, 0)], 1, 1, 2, 1, 1102, 3_800.0), // 0: SA 1102 located station -> Count
        ([(100, 0), (110, 0)], 2, 0, 2, 2, 1097, 800.0), // 1: PL 1097 unlocated DW median -> Estimate
        ([(200, 0), (210, 0)], 1, 0, 2, 1, 21, 298.0),   // 2: US 21 located B/E (Klondike) -> Count
        ([(300, 0), (310, 0)], 2, 0, 2, 1, 1041, 240.0), // 3: GB 1041 located prior-year -> Count
        ([(400, 0), (410, 0)], 1, 1, 1, 2, 9392, 40_000.0), // 4: JP 9392 unlocated est over cap -> Replace
        ([(500, 0), (510, 0)], 1, 0, 2, 1, 9865, 40_000.0), // 5: JP 9865 guessed over cap -> Cap
    ];
    let measured: ArrayRef = Arc::new(BooleanArray::from(vec![
        true, false, false, false, false, false,
    ]));
    let located: ArrayRef = Arc::new(BooleanArray::from(vec![
        true, false, true, true, false, false,
    ]));
    let held = held_counts_with_prediction(
        &road_table(&rows, Some(measured), Some(located)),
        &HashSet::new(),
        |m, _| Some(if m.0 < 150 { 20_000.0 } else { 2_000.0 }),
    )
    .unwrap();
    assert!(!held.implausible.contains(&0), "SA 1102 station stands");
    assert!(
        held.implausible.contains(&1),
        "PL 1097 unlocated DW replaced"
    );
    assert!(!held.implausible.contains(&2), "US 21 located B/E stands");
    assert!(
        !held.implausible.contains(&3),
        "GB 1041 located link stands"
    );
    assert!(held.implausible.contains(&4) && !held.capped.contains(&4));
    assert!(held.capped.contains(&5) && !held.implausible.contains(&5));
}

/// Trees without `traffic_observation_located` (frozen dev4 or earlier annual trees) keep
/// legacy `NETWORK_ESTIMATE_SOURCE_IDS` without replacing located US/GB estimates, while
/// `measured=true` already upgrades located stations like `1102` and malformed columns fail.
#[test]
fn legacy_and_partial_metadata_and_run_isolation_behave_safely() {
    let rows = [
        ([(0, 0), (10, 0)], 1, 0, 2, 1, 9865, 40_000.0),
        ([(100, 0), (110, 0)], 1, 0, 2, 1, 1050, 70_000.0),
        ([(200, 0), (210, 0)], 1, 1, 2, 1, 1102, 3_800.0),
    ];
    // Frozen dev4 (neither column): 9865 & 1050 cap, 1102 replaced as legacy estimate.
    let dev4 =
        held_counts_with_prediction(&road_table(&rows, None, None), &HashSet::new(), |_, _| {
            Some(20_000.0)
        })
        .unwrap();
    assert!(dev4.capped.contains(&0) && dev4.capped.contains(&1) && dev4.implausible.contains(&2));

    // Annual without `located` column: measured=true upgrades SA 1102 to Count immediately.
    let m: ArrayRef = Arc::new(BooleanArray::from(vec![false, false, true]));
    let pre_loc = held_counts_with_prediction(
        &road_table(&rows, Some(m), None),
        &HashSet::new(),
        |_, _| Some(20_000.0),
    )
    .unwrap();
    assert!(!pre_loc.implausible.contains(&2));

    // Unlocated unmeasured row does not bridge a measured run; located estimate joins it.
    let run = [
        ([(0, 0), (10, 0)], 0, 1, 2, 1, 21, 40_000.0),
        ([(10, 0), (20, 0)], 0, 1, 2, 1, 21, 10_000.0),
        ([(20, 0), (30, 0)], 0, 1, 2, 1, 21, 20_000.0),
    ];
    let rm = || -> ArrayRef { Arc::new(BooleanArray::from(vec![true, false, true])) };
    let unloc = held_counts_with_prediction(
        &road_table(
            &run,
            Some(rm()),
            Some(Arc::new(BooleanArray::from(vec![true, false, true]))),
        ),
        &HashSet::new(),
        |_, _| None,
    )
    .unwrap();
    assert_eq!(
        [
            unloc.of(0).flows[0],
            unloc.of(1).flows[0],
            unloc.of(2).flows[0]
        ],
        [40_000.0, 10_000.0, 20_000.0]
    );
    let loc = held_counts_with_prediction(
        &road_table(
            &run,
            Some(rm()),
            Some(Arc::new(BooleanArray::from(vec![true, true, true]))),
        ),
        &HashSet::new(),
        |_, _| None,
    )
    .unwrap();
    assert_eq!(
        [loc.of(0).flows[0], loc.of(1).flows[0], loc.of(2).flows[0]],
        [20_000.0, 20_000.0, 20_000.0]
    );

    // Schema errors are refused loudly.
    let one = [([(0, 0), (10, 0)], 1, 1, 2, 1, 21, 10_000.0)];
    let bad_type: ArrayRef = Arc::new(UInt8Array::from(vec![1u8]));
    assert!(
        held_counts_with_prediction(
            &road_table(&one, Some(bad_type), None),
            &HashSet::new(),
            |_, _| None
        )
        .is_err()
    );
    let with_null: ArrayRef = Arc::new(BooleanArray::from(vec![None]));
    assert!(
        held_counts_with_prediction(
            &road_table(&one, Some(with_null), None),
            &HashSet::new(),
            |_, _| None
        )
        .is_err()
    );
    let loc_only: ArrayRef = Arc::new(BooleanArray::from(vec![true]));
    assert!(
        held_counts_with_prediction(
            &road_table(&one, None, Some(loc_only)),
            &HashSet::new(),
            |_, _| None
        )
        .is_err()
    );
}

#[test]
fn a_cross_section_follows_its_own_carriageway() {
    let row = |vehicles: f64, cross_section: f64, oneway: bool| RowTraffic {
        flows: [vehicles, 0.0, 0.0, 0.0],
        cross_section,
        source: 23,
        estimated: 0,
        observation_estimated: 0,
        lanes: 2,
        oneway,
    };
    let held = HeldCounts {
        carried: vec![1, 1, 2, 3],
        rows: vec![
            row(1.0, 50_000.0, true),
            row(46_000.0, 92_000.0, true),
            row(10_000.0, 20_000.0, true),
            row(30_000.0, 30_000.0, false),
        ],
        implausible: HashSet::new(),
        capped: HashSet::new(),
    };
    assert_eq!(held.cross_section(0, 46_000.0, false), 95_999.0);
    assert_eq!(held.cross_section(0, 40_000.0, true), 0.0);
    assert_eq!(held.cross_section(3, 25_000.0, true), 25_000.0);
    assert_eq!(held.cross_section(2, 12_000.0, false), 24_000.0);
}
