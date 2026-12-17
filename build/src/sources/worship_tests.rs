//! Tests for `worship`.

use super::*;

#[test]
fn sites_are_read_and_filed_by_square() {
    let sites = WorshipSites::parse(
        "50.08\t14.42\tchristian\tchurch\t0\troman_catholic\n\
         50.0801\t14.4201\tunknown\tbell_tower\t32\t\n\
         13.75\t100.5\tbuddhist\tother\t0\t\n\
         41.0\t29.0\tmuslim\tminaret\t40\t\n\
         44.8\t20.46\tchristian\tchurch\t0\tserbian_orthodox\n",
    )
    .unwrap();
    let (gx, gy) = degrees_to_z30(50.08, 14.42);
    let square = crate::dev4::Square::of_z30(gx, gy);
    let prague = sites.in_square(square.x, square.y);
    assert_eq!(prague.len(), 2);
    assert_eq!(prague[0].religion, Religion::Christian);
    assert_eq!(prague[0].denomination, Denomination::Other);
    assert_eq!(prague[1].kind, SiteKind::BellTower);
    assert_eq!(prague[1].height_m, 32.0);
    let (gx, gy) = degrees_to_z30(44.8, 20.46);
    let belgrade = crate::dev4::Square::of_z30(gx, gy);
    let belgrade = sites.in_square(belgrade.x, belgrade.y);
    assert_eq!(belgrade[0].denomination, Denomination::Orthodox);
    let (gx, gy) = degrees_to_z30(41.0, 29.0);
    let istanbul = crate::dev4::Square::of_z30(gx, gy);
    let minaret = sites.in_square(istanbul.x, istanbul.y)[0];
    assert!(minaret.religion == Religion::Muslim && minaret.kind == SiteKind::Minaret);
    assert!(WorshipSites::parse("1\t2\tx\t\t0\n").is_err());
}

/// A church's node, its building's centroid and its bell tower 30 m away are one place; a
/// second church 200 m away is another.
#[test]
fn sites_within_reach_group() {
    let site = |lat: f64, lon: f64| WorshipSite {
        lat,
        lon,
        religion: Religion::Christian,
        kind: SiteKind::Church,
        height_m: 0.0,
        denomination: Denomination::Untagged,
    };
    let sites = [
        site(50.0, 14.0),
        site(50.00005, 14.0),
        site(50.0, 14.0004),
        site(50.0018, 14.0),
    ];
    let refs: Vec<&WorshipSite> = sites.iter().collect();
    assert_eq!(groups(&refs), vec![vec![0, 1, 2], vec![3]]);
    let host = |lat: f64, worship: bool| Host {
        centre: (lat, 14.0),
        height_m: 10.0,
        footprint_id: lat.to_bits(),
        name: String::new(),
        worship,
        group_key: lat.to_bits(),
    };
    let hosts = [
        host(50.0001, false),
        host(50.0003, true),
        host(50.001, true),
    ];
    let chosen = nearest_host((50.0, 14.0), &hosts).unwrap();
    assert!(
        chosen.worship && chosen.centre.0 == 50.0003,
        "a church before a nearer house"
    );
    assert!(nearest_host((50.01, 14.0), &hosts).is_none());
}
