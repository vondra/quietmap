//! Tests for `people`.

use super::*;
use crate::sources::venues::Seating;

fn site(lat: f64, lon: f64, kind: VenueKind) -> VenueSite {
    VenueSite {
        lat,
        lon,
        kind,
        seating: Seating::Unknown,
        area_m2: 0.0,
        hours: None,
        name: String::new(),
    }
}

/// Four bars and a restaurant within 20 m weigh 3.8: each carries a fifth of the segment's
/// crowd; a lone bar 200 m away and a café carry none.
#[test]
fn clustered_places_share_their_street_crowd() {
    let mut sites: Vec<VenueSite> = (0..4)
        .map(|i| site(41.38, 2.17 + f64::from(i) * 0.00005, VenueKind::Bar))
        .collect();
    sites.push(site(41.38005, 2.17, VenueKind::Restaurant));
    sites.push(site(41.382, 2.17, VenueKind::Bar));
    sites.push(site(41.38, 2.17001, VenueKind::Cafe));
    let shares = crowd_shares(&sites);
    let expected = street_crowd_dba(3.8).unwrap() - 10.0 * 5f64.log10();
    assert!((shares[0].unwrap() - expected).abs() < 1e-9);
    assert_eq!(shares[5], None);
    assert_eq!(shares[6], None);
}
