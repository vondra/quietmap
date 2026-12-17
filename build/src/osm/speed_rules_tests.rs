//! Tests for `speed_rules`.

use super::*;

#[test]
fn laws_are_instance_inputs_and_explicit_unknown_keeps_precedence() {
    let rules: SpeedRules = serde_json::from_value(serde_json::json!({
        "rows": [{"token":"xy:urban","speed":50,"minimum_lanes_per_direction":2}, {"token":"xy:urban","speed":30}],
        "aliases": {"xz":"xy"}, "zone_units": {"xy":"mph"}
    })).unwrap();
    let mut tags = Tags::from([
        ("highway".into(), "primary".into()),
        ("maxspeed:type".into(), "XZ:urban".into()),
        ("lanes".into(), "4".into()),
    ]);
    assert_eq!(rules.road_speed(&tags), 50);
    assert_eq!(SpeedRules::default().road_speed(&tags), 0);
    assert_eq!(SpeedRules::default().explicit_speed("XY:zone25"), 0);
    tags.insert("lanes".into(), "2".into());
    assert_eq!(rules.road_speed(&tags), 30);
    assert_eq!(rules.explicit_speed("XY:zone25"), 40);
    assert_eq!(rules.explicit_speed("XZ-AB:zone25"), 40);
    tags.insert("maxspeed".into(), "signals".into());
    assert_eq!(rules.road_speed(&tags), 0);
    tags.insert("maxspeed".into(), "60 mph".into());
    assert_eq!(rules.road_speed(&tags), 97);
}

#[test]
fn road_only_laws_never_become_posted_railway_speeds() {
    let rules: SpeedRules = serde_json::from_value(serde_json::json!({
        "rows": [{"token":"xy:urban","speed":30,"road_only":true},
                 {"token":"xy:rural","speed":80}],
        "aliases": {}, "zone_units": {}
    }))
    .unwrap();
    let tags = Tags::from([("maxspeed".into(), "XY:urban".into())]);
    assert_eq!(rules.road_speed(&tags), 30);
    assert_eq!(rules.explicit_speed("XY:urban"), 0);
    assert_eq!(rules.explicit_speed("XY:rural"), 80);
}
