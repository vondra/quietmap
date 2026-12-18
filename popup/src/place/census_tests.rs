//! Tests of a building's census: what it leaves of the receivers for the rows merged after it.

use super::*;
use crate::percentiles::tests::{contributor, selection};
use crate::place::rows::merge_contributors;
use crate::place::rows::tests::two_facade_place;
use physics::bands::BANDS;
use tiles::sources::{Attribute, Layer, Sources, encode};

/// Under `exact` too a source's bands are its receivers' weighted mean spectrum: the census reads
/// the receivers' contributors and leaves them to the merge. Taken by the census, the merge had
/// the lowest wall's spectrum alone.
#[test]
fn an_exact_census_leaves_the_receivers_spectra_to_the_rows() {
    let place = two_facade_place();
    let plant = Attribute {
        layer: Layer::Industry,
        height_m: 4.0,
        ground_percent: 0,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: 0,
        emission: [[60.0; BANDS]; PERIODS],
        display: Vec::new(),
    };
    let bytes = encode(&[], &[plant], &[]);
    let mut cache = DisplayCache::empty(1);
    cache.set_ring(
        0,
        1,
        vec![(0, place.centre, Sources::parse(&bytes).unwrap())],
    );
    let heard = |low: f64, high: f64| {
        let mut heard = contributor(0, Layer::Industry, 40.0, 100.0);
        (heard.band_hours[0], heard.band_hours[4]) = (low, high);
        selection(Layer::Industry, vec![heard])
    };
    let mut layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 2)).collect();
    let industry = (layers.iter_mut().find(|l| l.layer == Layer::Industry)).unwrap();
    industry.receivers = vec![heard(2.0, 6.0), heard(6.0, 2.0)];
    let reduced = census_reduce(
        &layers,
        None,
        &[true; 6],
        &[true; 6],
        &place,
        &[],
        &[[0.0; PERIODS]; 2],
        &[FlightPasses::default(), FlightPasses::default()],
        [0.0; 24],
        &Attributes::default(),
        &cache,
        true,
        1,
    )
    .unwrap();
    let merged = merge_contributors(
        &layers,
        &place,
        Some(&reduced.group_shares),
        Some((&reduced.energy_override, &reduced.complete_walls, &[])),
    );
    let bands = merged[0].band_hours;
    assert!(bands[0] > 0.0 && bands[0] == bands[4], "{bands:?}");
}
