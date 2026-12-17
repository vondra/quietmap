//! Tests for `presence`.

use super::*;

#[test]
fn tiff_csv_and_empty_reports_preserve_hours_coordinates_and_missingness() {
    let root = std::env::temp_dir().join(format!("qm-ship-reports-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let tiff = root.join("tiff.zip");
    let csv = root.join("csv.zip");
    let empty = root.join("empty.zip");
    std::fs::write(
        &tiff,
        include_bytes!("../../../test-data/ship-presence-tiff.zip"),
    )
    .unwrap();
    std::fs::write(
        &csv,
        include_bytes!("../../../test-data/ship-presence-csv.zip"),
    )
    .unwrap();
    std::fs::write(&empty, []).unwrap();
    let expected = BTreeMap::from([((4000, 60000), 5.0), ((4010, 59990), 7.0)]);
    assert_eq!(
        cells(&tiff, "presence.tif", "presence.csv", 0.01).unwrap(),
        expected
    );
    assert_eq!(
        cells(&csv, "presence.tif", "presence.csv", 0.01).unwrap(),
        expected
    );
    assert!(
        cells(&empty, "presence.tif", "presence.csv", 0.01)
            .unwrap()
            .is_empty()
    );
    assert!(cells(&csv, "wrong.tif", "wrong.csv", 0.01).is_err());
    std::fs::remove_dir_all(root).unwrap();
}
