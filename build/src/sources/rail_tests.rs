//! Tests for `rail`.

use super::*;

/// A line too rare for tenths keeps its trains in the display the time statistics read.
#[test]
fn rare_trains_keep_three_digits() {
    assert_eq!(display_trains(0.0412), 0.0412);
    assert_eq!(display_trains(12.345), 12.3);
    assert_eq!(display_trains(123.4), 123.0);
    assert_eq!(display_trains(0.0), 0.0);
}

/// A passenger-only row joined to a longer row with guessed freight emits zero freight with
/// normalized provenance (`status = 2`, `source = 0`, `cal_est = 0`) while keeping the run's
/// passenger trains; observed freight on a passenger-only row is kept intact.
#[test]
fn convert_normalizes_suppressed_guessed_freight_and_keeps_observed_freight() {
    use arrow_array::{
        ArrayRef, BooleanArray, Float32Array, Float64Array, Int32Array, Int64Array, RecordBatch,
        StringArray, UInt8Array, UInt16Array,
    };
    use arrow_ipc::writer::FileWriter;
    use arrow_schema::Schema;
    use serde_json::json;
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let square = Square { x: 256, y: 256 };
    let sq_dir = dir.path().join("z9/256/256");
    std::fs::create_dir_all(&sq_dir).unwrap();

    let (x0, y0) = crate::geometry::lonlat_to_grid(0.1, -0.1);
    let (x1, y1) = crate::geometry::lonlat_to_grid(0.1005, -0.1);
    let (x2, y2) = crate::geometry::lonlat_to_grid(0.103, -0.1);
    let (ox0, oy0) = crate::geometry::lonlat_to_grid(0.2, -0.2);
    let (ox1, oy1) = crate::geometry::lonlat_to_grid(0.201, -0.2);

    let batch = RecordBatch::try_from_iter([
        (
            "osm_id",
            Arc::new(Int64Array::from(vec![10, 11, 12])) as ArrayRef,
        ),
        ("start_gx", Arc::new(Int32Array::from(vec![x0, x1, ox0]))),
        ("start_gy", Arc::new(Int32Array::from(vec![y0, y1, oy0]))),
        ("end_gx", Arc::new(Int32Array::from(vec![x1, x2, ox1]))),
        ("end_gy", Arc::new(Int32Array::from(vec![y1, y2, oy1]))),
        (
            "length_m",
            Arc::new(Float32Array::from(vec![55.0, 280.0, 110.0])),
        ),
        ("rail_type", Arc::new(UInt8Array::from(vec![0, 0, 0]))),
        ("usage", Arc::new(UInt8Array::from(vec![0, 0, 0]))),
        ("maxspeed", Arc::new(UInt16Array::from(vec![160, 160, 160]))),
        (
            "country_iso",
            Arc::new(UInt16Array::from(vec![u16::from_le_bytes(*b"TR"); 3])),
        ),
        ("tunnel", Arc::new(BooleanArray::from(vec![false; 3]))),
        ("bridge", Arc::new(BooleanArray::from(vec![false; 3]))),
        ("highspeed", Arc::new(BooleanArray::from(vec![false; 3]))),
        (
            "name",
            Arc::new(StringArray::from(vec![
                Some("PaxOnly"),
                Some("Ordinary"),
                Some("ObservedMode1"),
            ])),
        ),
        (
            "ref",
            Arc::new(StringArray::from(vec![None::<&str>, Some("R1"), None])),
        ),
        ("traffic_mode", Arc::new(UInt8Array::from(vec![1, 0, 1]))),
        ("passenger_matching", Arc::new(UInt8Array::from(vec![0; 3]))),
        (
            "passenger_status",
            Arc::new(UInt8Array::from(vec![1, 1, 1])),
        ),
        ("freight_status", Arc::new(UInt8Array::from(vec![2, 1, 1]))),
        (
            "passenger_source_id",
            Arc::new(UInt16Array::from(vec![100, 100, 100])),
        ),
        (
            "freight_source_id",
            Arc::new(UInt16Array::from(vec![0, 9793, 111])),
        ),
        (
            "trains_passenger_day",
            Arc::new(Float64Array::from(vec![20.0, 50.0, 30.0])),
        ),
        (
            "trains_passenger_evening",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "trains_passenger_night",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "trains_freight_day",
            Arc::new(Float64Array::from(vec![0.0, 10.0, 12.0])),
        ),
        (
            "trains_freight_evening",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "trains_freight_night",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "passenger_missing_calendar_estimate_day",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "passenger_missing_calendar_estimate_evening",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "passenger_missing_calendar_estimate_night",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "freight_missing_calendar_estimate_day",
            Arc::new(Float64Array::from(vec![0.0, 4.0, 3.0])),
        ),
        (
            "freight_missing_calendar_estimate_evening",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
        (
            "freight_missing_calendar_estimate_night",
            Arc::new(Float64Array::from(vec![0.0; 3])),
        ),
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
    let file = std::fs::File::create(sq_dir.join("railways.arrow")).unwrap();
    let mut writer = FileWriter::try_new(file, &schema).unwrap();
    writer
        .write(&batch.with_schema(Arc::new(schema)).unwrap())
        .unwrap();
    writer.finish().unwrap();

    let dev4 = Dev4 {
        prepared: dir.path().to_path_buf(),
        rasters: std::path::PathBuf::new(),
    };
    let mut out = Vec::new();
    let emitted = convert(
        (
            &dev4,
            &FreightNetwork::default(),
            SourceTables::test_fixture(),
        ),
        square,
        &Decks::default(),
        &mut out,
    )
    .unwrap();
    assert_eq!(emitted, 3);

    let by_name = |name: &str| {
        out.iter()
            .find(|piece| piece.attribute.display[0] == json!(name))
            .unwrap()
    };
    // PaxOnly (mode=1 joined to Ordinary): inherits 50 pax, suppresses guessed freight 9793
    // and normalizes freight status/source/calendar-estimate share.
    let pax_only = &by_name("PaxOnly").attribute.display;
    assert_eq!(pax_only[4], json!(50.0));
    assert_eq!(pax_only[7], json!(0.0));
    assert_eq!(pax_only[11], json!(2));
    assert_eq!(pax_only[16], json!(0));
    assert_eq!(pax_only[18], json!(0.0));

    // Ordinary (mode=0): keeps 50 pax and TR-scaled guessed freight (source 9793).
    let tr_scale = SourceTables::test_fixture()
        .train_scales
        .get(*b"TR")
        .unwrap()
        .scales[0];
    let ordinary = &by_name("Ordinary").attribute.display;
    assert_eq!(ordinary[4], json!(50.0));
    assert_eq!(ordinary[7], json!(display_trains(10.0 * tr_scale)));
    assert_eq!(ordinary[16], json!(9793));

    // ObservedMode1 (mode=1 with observed source 111): keeps 12 freight and source 111.
    let observed = &by_name("ObservedMode1").attribute.display;
    assert_eq!(observed[4], json!(30.0));
    assert_eq!(observed[7], json!(12.0));
    assert_eq!(observed[16], json!(111));
}
