//! Tests for `footprint_spool`.

use super::*;

#[test]
fn spills_preserve_degree_and_publisher_order_and_exact_observation_bytes() {
    let temporary = tempfile::tempdir().unwrap();
    let row = |latitude, height| Observation {
        kind: observations::FOOTPRINT,
        geometry: Some(vec![1, 2, 3]),
        longitude: 14.0,
        latitude,
        height_m: Some(height),
        floors: 0,
        building_type: None,
        envelope: 1,
        open_roof: false,
        owned: true,
    };
    let mut expected = vec![row(50.2, 3.0), row(49.8, 1.0), row(50.1, 2.0)];
    let mut spool = Footprints::new(3, temporary.path(), "2024").unwrap();
    spool.buffer_limit = 1;
    for value in &expected {
        spool.push(1, value.clone()).unwrap();
        assert_eq!(spool.buffered_bytes, 0);
    }
    spool.flush().unwrap();
    assert!(spool.take(0).unwrap().is_empty());
    expected.sort_by_key(|row| [row.latitude.floor() as i16, row.longitude.floor() as i16]);
    let actual = spool.take(1).unwrap();
    let before = temporary.path().join("before.arrow");
    let after = temporary.path().join("after.arrow");
    observations::write(&before, &expected, "2024").unwrap();
    observations::write(&after, &actual, "2024").unwrap();
    assert_eq!(
        std::fs::read(before).unwrap(),
        std::fs::read(after).unwrap()
    );
    let scratch = spool.directory.path().to_owned();
    drop(spool);
    assert!(!scratch.exists());
}
