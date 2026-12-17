//! Tests for `osm_auxiliary`.

use super::*;

#[test]
fn mapped_inventories_read_manifest_aliases_without_filename_extensions() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    fs::create_dir(root.join("2000")).unwrap();
    let xml = root.join("mapped.osm");
    fs::write(&xml, r#"<osm version="0.6">
<node id="1" lat="50" lon="14"><tag k="amenity" v="cafe"/></node>
<node id="2" lat="50.01" lon="14.01"><tag k="amenity" v="place_of_worship"/><tag k="religion" v="christian"/></node>
<way id="10"><nd ref="1"/><nd ref="2"/></way>
<node id="3" lat="50.02" lon="14.02"><tag k="tourism" v="hotel"/><tag k="rooms" v=" 12 "/></node>
<node id="4" lat="50.02" lon="14.021"><tag k="tourism" v="apartment"/><tag k="rooms" v="3"/></node>
<node id="5" lat="50.03" lon="14.03"/><node id="6" lat="50.03" lon="14.04"/>
<node id="7" lat="50.04" lon="14.04"/><node id="8" lat="50.04" lon="14.03"><tag k="rooms" v="2"/></node>
<node id="9" lat="50.05" lon="14.05"><tag k="tourism" v="guest_house"/><tag k="rooms" v="many"/></node>
<way id="10"><nd ref="1"/><nd ref="2"/></way>
<way id="11"><nd ref="5"/><nd ref="6"/><nd ref="7"/><nd ref="8"/><nd ref="5"/><tag k="building" v="hotel"/><tag k="rooms" v="40"/></way>
<relation id="20"><member type="way" ref="10" role=""/><tag k="type" v="route"/><tag k="route" v="bus"/><tag k="interval" v="10"/></relation>
</osm>"#).unwrap();
    assert!(
        Command::new("osmium")
            .arg("cat")
            .arg(&xml)
            .args(["-f", "pbf", "-o"])
            .arg(root.join("2000/osm"))
            .status()
            .unwrap()
            .success()
    );
    let manifest = serde_json::json!({"year":"2000", "built":false, "as_of":"2001-01-01",
            "flows":{"start":"2000-01-01","end":"2001-01-01"}, "unavailable":[], "inputs":[{
                "id":"osm","kind":"prepare-osm","region":"world","publisher":"Test",
                "url":"https://example.org/osm","observed":{"start":"2000","end":"2000"},
                "published":null,"public_ok":true,"licence":"CC0","description":"Mapped activities.","depends_on":[]}]});
    let path = root.join("year.json");
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let inputs = YearInputs::read(&path, root).unwrap();
    for kind in ["bus", "worship", "venues"] {
        let out = root.join(kind);
        build(kind, &inputs, &out, &root.join(format!("{kind}-scratch"))).unwrap();
        let rows = fs::read_to_string(out).unwrap();
        assert_eq!(rows.lines().count(), 1, "{kind}: {rows}");
    }
    // A hotel node and a hotel building that state their rooms, the way at its ring's mean;
    // an apartment, an untagged vertex and a count in words state none.
    build(
        "lodgings",
        &inputs,
        &root.join("lodgings"),
        &root.join("lodgings-scratch"),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("lodgings")).unwrap(),
        "node\t3\t50.0200000\t14.0200000\t12\nway\t11\t50.0350000\t14.0350000\t40\n"
    );
}
