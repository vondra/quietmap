//! Tests for `mop`.

#[test]
fn two_unequal_legs_of_one_route_cannot_be_identified_by_the_station_point() {
    let rows=super::unambiguous_legs(&serde_json::json!({"ROL_RAMA_1":"J-40","TMDA_RAMA_1":7582,"ROL_RAMA_2":"J-40","TMDA_RAMA_2":5235,"ROL_RAMA_3":"J-300-I","TMDA_RAMA_3":4142})).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows["J-300-I"], 4142.0);
}
