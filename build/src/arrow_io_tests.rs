//! Unit tests for Arrow IPC column projection and typed accessors.

use super::*;
use arrow_array::{Float32Array, Int32Array, StringArray};
use arrow_ipc::writer::FileWriter;
use arrow_schema::{DataType, Field, Schema};
use std::sync::Arc;

#[test]
fn read_table_projects_named_columns_and_preserves_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.arrow");
    let schema = Arc::new(Schema::new_with_metadata(
        vec![
            Field::new("id", DataType::Int32, false),
            Field::new("label", DataType::Utf8, true),
            Field::new("value", DataType::Float32, true),
        ],
        HashMap::from([("contract".into(), "v1".into())]),
    ));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(vec![10, 20])),
            Arc::new(StringArray::from(vec![Some("a"), None])),
            Arc::new(Float32Array::from(vec![Some(3.5), Some(-1.0)])),
        ],
    )
    .unwrap();
    let mut writer = FileWriter::try_new(File::create(&path).unwrap(), &schema).unwrap();
    writer.write(&batch).unwrap();
    writer.finish().unwrap();

    let projected = read_table(&path, Some(&["label", "value"]))
        .unwrap()
        .unwrap();
    require_stamp(&projected, "contract", "v1").unwrap();
    assert_eq!(projected.batches.len(), 1);
    let b = &projected.batches[0];
    assert_eq!(b.num_columns(), 2);
    assert!(column::<Int32Array>(b, "id").is_err());
    let labels = column::<StringArray>(b, "label").unwrap();
    let values = column::<Float32Array>(b, "value").unwrap();
    assert_eq!(text(labels, 0), "a");
    assert_eq!(text(labels, 1), "");
    assert_eq!(positive(values, 0), Some(3.5));
    assert_eq!(positive(values, 1), None);
    assert!(
        read_table(&dir.path().join("missing.arrow"), None)
            .unwrap()
            .is_none()
    );
}
