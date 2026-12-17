//! Tests for `cache`.

#[test]
fn only_the_same_model_resumes_completed_raster_squares() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("cache");
    let model = serde_json::json!({"manifest":"year-a","sources":["raw-dem-a"]});
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("model.json.tmp"), b"interrupted receipt").unwrap();
    super::prepare_identity(&root, &model).unwrap();
    std::fs::write(root.join("completed-square"), b"verified nodes").unwrap();
    super::prepare_identity(&root, &model).unwrap();
    assert_eq!(
        std::fs::read(root.join("completed-square")).unwrap(),
        b"verified nodes"
    );
    assert!(super::prepare_identity(&root, &serde_json::json!({"manifest":"year-b"})).is_err());
    std::fs::remove_file(root.join("model.json")).unwrap();
    assert!(super::prepare_identity(&root, &model).is_err());
}
