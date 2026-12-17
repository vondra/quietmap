//! Tests for `dataset`.

use super::*;
use crate::facilities::prepare::Receipt;
use serde_json::json;

#[test]
fn source_outlines_require_two_rings_including_wrapped_longitude() {
    let target = Square { x: 0, y: 0 };
    let mut dataset = Dataset {
        root: PathBuf::new(),
        year: String::new(),
        input_hash: String::new(),
        squares: target
            .with_neighbours()
            .iter()
            .map(|s| [s.x, s.y])
            .collect(),
    };
    assert!(dataset.require_source_context(&[target]).is_err());
    dataset.squares = target
        .with_neighbours()
        .into_iter()
        .flat_map(Square::with_neighbours)
        .map(|s| [s.x, s.y])
        .collect();
    assert!(dataset.require_source_context(&[target]).is_ok());
    dataset.squares.remove(&[510, 0]);
    assert!(dataset.require_source_context(&[target]).is_err());
}

#[test]
fn missing_unprepared_and_foreign_manifest_inputs_are_errors_not_empty_squares() {
    let temporary = tempfile::tempdir().unwrap();
    let manifest_path = temporary.path().join("manifest.json");
    let mut manifest = json!({"year":"2000","built":false,"as_of":"2001-01-01",
        "flows":{"start":"2000-01-01","end":"2001-01-01"},"unavailable":[],
        "inputs":[{"id":"facilities","kind":"facilities","region":"world","publisher":"test",
            "url":"https://example.org","observed":{"start":"2000","end":"2000"},
            "published":null,"licence":"CC0","public_ok":true,"depends_on":[],"description":"test"}]});
    for (id, kind) in [
        ("model", "facility-model"),
        ("observations", "facility-observations"),
    ] {
        let mut input = manifest["inputs"][0].clone();
        input["id"] = id.into();
        input["kind"] = kind.into();
        manifest["inputs"].as_array_mut().unwrap().push(input);
    }
    std::fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let root = temporary.path().join("2000/facilities");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.parent().unwrap().join("model"), "{}").unwrap();
    std::fs::write(
        root.parent().unwrap().join("observations"),
        "normalized fixture",
    )
    .unwrap();
    let inputs = YearInputs::read(&manifest_path, temporary.path()).unwrap();
    assert!(Dataset::open(&inputs).is_err());
    let hash = classified_inputs(&inputs).unwrap();
    let receipt = Receipt {
        input_sha256: hash.clone(),
        year: "2000".into(),
        squares: vec![[1, 2]],
    };
    std::fs::write(
        root.join("complete.json"),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
    let dataset = Dataset::open(&inputs).unwrap();
    assert!(
        dataset
            .rows(Square { x: 1, y: 2 }, records::INDUSTRY)
            .is_err()
    );
    assert!(
        dataset
            .rows(Square { x: 1, y: 3 }, records::INDUSTRY)
            .is_err()
    );
    records::write(&root.join("z9/1/2/facilities.arrow"), &[], "2000", &hash).unwrap();
    assert!(
        dataset
            .rows(Square { x: 1, y: 2 }, records::INDUSTRY)
            .unwrap()
            .is_empty()
    );
    let file = root.join("z9/1/2/facilities.arrow");
    assert!(records::read(&file, "2000", "different inputs", (None, None)).is_err());
    std::fs::write(&manifest_path, format!("{}\n", manifest)).unwrap();
    assert!(Dataset::open(&inputs).is_ok());
    std::fs::write(root.parent().unwrap().join("model"), "{\"changed\":true}").unwrap();
    assert!(Dataset::open(&inputs).is_err());
    std::fs::write(root.parent().unwrap().join("model"), "{}").unwrap();
    std::fs::write(
        root.parent().unwrap().join("observations"),
        "changed observations",
    )
    .unwrap();
    assert!(Dataset::open(&inputs).is_err());
}
