//! Tests for `ownership`.

use super::*;

#[test]
fn unnamed_geometry_keeps_its_key_when_reordered_or_reversed() {
    let pieces = [
        [[50.0, 179.990], [50.0, 179.995]],
        [[50.0, 179.995], [50.0, -179.999]],
    ];
    let mut reversed = pieces.map(|[a, b]| [b, a]);
    reversed.reverse();
    let original = airport_of(&pieces, &[]);
    assert_eq!(original, airport_of(&reversed, &[]));
    assert_eq!(original.key, "airstrip 50.00,179.99");
}

#[test]
fn a_shared_identifier_cannot_allocate_counts_across_disjoint_aerodromes() {
    let first = Aerodrome {
        osm_id: 1,
        airport: Airport {
            key: "SHARED".into(),
            name: String::new(),
        },
        centre: [50.0, 14.0],
        area_m2: 0.0,
        radius_m: AERODROME_MIN_RADIUS_M,
        footprint: None,
    };
    let mut other = first.clone();
    other.osm_id = 2;
    other.centre = [50.01, 14.0];
    assert!(ambiguous_airport_keys(&[first.clone(), other.clone()]).is_empty());
    other.centre = [60.0, -150.0];
    assert_eq!(
        ambiguous_airport_keys(&[first, other]),
        HashSet::from(["SHARED".into()])
    );
}

#[test]
fn a_whole_runway_belongs_to_its_footprint_despite_a_closer_neighbour() {
    let airport = |osm_id, key: &str, centre, bounds: Option<[[f64; 2]; 4]>| Aerodrome {
        osm_id,
        airport: Airport {
            key: key.into(),
            name: key.into(),
        },
        centre,
        area_m2: if bounds.is_some() { 1_000_000.0 } else { 0.0 },
        radius_m: AERODROME_MIN_RADIUS_M,
        footprint: bounds
            .and_then(|ring| PreparedRing::new(&ring.map(|p| degrees_to_z30(p[0], p[1]))))
            .map(Arc::new),
    };
    let aerodromes = [
        airport(1, "NEAR", [50.0, 14.0], None),
        airport(
            2,
            "OWNER",
            [50.01, 14.02],
            Some([
                [49.999, 13.999],
                [49.999, 14.03],
                [50.002, 14.03],
                [50.002, 13.999],
            ]),
        ),
    ];
    let pieces = [
        [[50.0, 14.0], [50.0, 14.003]],
        [[50.0, 14.003], [50.0, 14.006]],
    ];
    assert_eq!(airport_of(&pieces, &aerodromes).key, "OWNER");
    assert_eq!(airport_of(&pieces, &aerodromes[..1]).key, "NEAR");
    let mut reversed = pieces;
    reversed.reverse();
    assert_eq!(airport_of(&reversed, &aerodromes).key, "OWNER");
    let point = [[[50.0, 14.0]; 2]];
    assert_eq!(airport_of(&point, &aerodromes).key, "OWNER");
    assert_eq!(airport_of(&point, &aerodromes[..1]).key, "NEAR");

    let mut smaller = aerodromes[1].clone();
    smaller.osm_id = 0;
    smaller.airport.key = "INNER".into();
    smaller.area_m2 /= 2.0;
    smaller.footprint = PreparedRing::new(
        &[
            [49.999, 13.999],
            [49.999, 14.008],
            [50.001, 14.008],
            [50.001, 13.999],
        ]
        .map(|p| degrees_to_z30(p[0], p[1])),
    )
    .map(Arc::new);
    let nested = [smaller, aerodromes[1].clone()];
    assert_eq!(airport_of(&pieces, &nested).key, "OWNER");
}
