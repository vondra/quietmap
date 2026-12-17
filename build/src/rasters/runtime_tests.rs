//! Tests for `runtime`.

use super::*;
#[test]
fn declared_bundle_refuses_changed_missing_and_extra_files() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("proj.db"), b"original").unwrap();
    let files = BTreeMap::from([(
        "proj.db".into(),
        format!("{:x}", Sha256::digest(b"original")),
    )]);
    verify_bundle(root.path(), &files).unwrap();
    std::fs::write(root.path().join("other"), b"extra").unwrap();
    assert!(verify_bundle(root.path(), &files).is_err());
    std::fs::remove_file(root.path().join("other")).unwrap();
    std::fs::write(root.path().join("proj.db"), b"changed").unwrap();
    assert!(verify_bundle(root.path(), &files).is_err());
    std::fs::remove_file(root.path().join("proj.db")).unwrap();
    assert!(verify_bundle(root.path(), &files).is_err());
}
