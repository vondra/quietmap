//! Tests for `output_paths`.

use super::*;

#[test]
fn scratch_alias_and_existing_topology_are_rejected_before_writes() {
    let root = std::env::temp_dir().join(format!("qm-osm-paths-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let output = root.join("output");
    let scratch = root.join("scratch");
    assert!(validate(&output, &scratch).is_ok());
    std::os::unix::fs::symlink(&root, root.join("alias")).unwrap();
    assert!(validate(&output, &root.join("alias/output")).is_err());
    assert!(validate(&output, &output.join("nested")).is_err());
    let global = super::super::transport::year_sibling_path(&output, "train-routes").unwrap();
    std::fs::write(&global, b"existing").unwrap();
    assert!(validate(&output, &scratch).is_err());
    assert_eq!(std::fs::read(global).unwrap(), b"existing");
    assert!(!output.exists() && !scratch.exists());
    std::fs::remove_dir_all(root).unwrap();
}
