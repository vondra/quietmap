//! Read Arrow IPC tables with optional column projection and typed column accessors.

use arrow_array::types::ArrowPrimitiveType;
use arrow_array::{Array, Float32Array, PrimitiveArray, RecordBatch, StringArray};
use arrow_ipc::reader::FileReader;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

/// An Arrow IPC file read into memory: its schema metadata and record batches.
pub struct Table {
    pub metadata: HashMap<String, String>,
    pub batches: Vec<RecordBatch>,
}

/// Opens an Arrow IPC reader with optional column projection by name (`None` reads all columns).
/// Returns `Ok(None)` when `path` does not exist.
pub fn open_reader(
    path: &Path,
    columns: Option<&[&str]>,
) -> Result<Option<FileReader<BufReader<File>>>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let reader = FileReader::try_new(BufReader::new(file), None)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let Some(names) = columns else {
        return Ok(Some(reader));
    };
    let schema = reader.schema();
    let projection = names
        .iter()
        .map(|name| {
            schema
                .index_of(name)
                .map_err(|error| format!("{}: {error}", path.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let reader = FileReader::try_new(BufReader::new(file), Some(projection))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Some(reader))
}

/// Opens an Arrow IPC file that must exist, with optional column projection by name.
pub fn open_required(
    path: &Path,
    columns: Option<&[&str]>,
) -> Result<FileReader<BufReader<File>>, String> {
    open_reader(path, columns)?.ok_or_else(|| format!("{}: file not found", path.display()))
}

/// Reads an Arrow IPC table, optionally projecting only the named `columns`.
/// Returns `Ok(None)` when `path` does not exist.
pub fn read_table(path: &Path, columns: Option<&[&str]>) -> Result<Option<Table>, String> {
    let Some(reader) = open_reader(path, columns)? else {
        return Ok(None);
    };
    let metadata = reader.schema().metadata().clone().into();
    let batches = reader
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Some(Table { metadata, batches }))
}

/// Require a schema stamp, so a converter never reads a table of another contract.
pub fn require_stamp(table: &Table, key: &str, value: &str) -> Result<(), String> {
    require_value(table.metadata.get(key).map(String::as_str), key, value)
}

/// Require a schema metadata entry on an Arrow schema.
pub fn require_schema_stamp(
    schema: &arrow_schema::Schema,
    key: &str,
    value: &str,
) -> Result<(), String> {
    require_value(schema.metadata().get(key).map(String::as_str), key, value)
}

fn require_value(found: Option<&str>, key: &str, value: &str) -> Result<(), String> {
    match found {
        Some(actual) if actual == value => Ok(()),
        other => Err(format!("stamp {key}: expected {value:?}, found {other:?}")),
    }
}

/// A column of a batch as a trait object.
pub fn column_ref<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a dyn Array, String> {
    batch
        .column_by_name(name)
        .map(|column| column.as_ref())
        .ok_or_else(|| format!("column {name} missing"))
}

/// A typed column of a batch.
pub fn column<'a, T: 'static>(batch: &'a RecordBatch, name: &str) -> Result<&'a T, String> {
    batch
        .column_by_name(name)
        .and_then(|column| column.as_any().downcast_ref::<T>())
        .ok_or_else(|| format!("column {name} missing or of another type"))
}

/// A nullable text cell; null reads as empty.
pub fn text(values: &StringArray, row: usize) -> &str {
    if values.is_valid(row) {
        values.value(row)
    } else {
        ""
    }
}

/// A nullable cell of a primitive column.
pub fn cell<T: ArrowPrimitiveType>(values: &PrimitiveArray<T>, row: usize) -> Option<T::Native> {
    values.is_valid(row).then(|| values.value(row))
}

/// A nullable float cell when it is positive.
pub fn positive(values: &Float32Array, row: usize) -> Option<f64> {
    cell(values, row)
        .filter(|value| *value > 0.0)
        .map(f64::from)
}

#[cfg(test)]
#[path = "arrow_io_tests.rs"]
mod tests;
