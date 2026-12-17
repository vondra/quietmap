//! Tests for `signs`.

use super::*;

#[test]
fn main_roads_are_signed_from_walking_pace_to_the_fastest_legal_limit() {
    let fastest =
        fastest_legal_kmh(&crate::source_tables::SourceTables::test_fixture().legal_speeds);
    assert_eq!(fastest, 140);
    assert_eq!(
        signed_speed(3, 4, fastest),
        None,
        "a secondary road at 4 km/h"
    );
    assert_eq!(signed_speed(2, 254, fastest), None, "the clamp");
    assert_eq!(signed_speed(0, 140, fastest), Some(140));
    assert_eq!(signed_speed(0, 141, fastest), None);
    assert_eq!(signed_speed(4, 10, fastest), Some(10));
    assert_eq!(
        signed_speed(6, 5, fastest),
        Some(5),
        "a living street at walking pace"
    );
    assert_eq!(
        signed_speed(0, DERESTRICTED_CODE, fastest),
        Some(DERESTRICTED_CODE)
    );
    assert_eq!(signed_speed(2, 0, fastest), None, "nothing posted");
}
