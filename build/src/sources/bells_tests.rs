//! Tests for `bells`.

use super::*;
use crate::sources::events::event_emission;

/// A Czech parish church: prayer ringing at noon and in the evening, in the morning before 07
/// h, the Sunday peal; a German one strikes the quarters by day and evening, a Swiss one at
/// night too; a Serbian (Orthodox) one rings before Saturday's and Sunday's services only;
/// outside Europe nothing is known.
#[test]
fn bells_ring_their_countrys_schedule() {
    let tables = SourceTables::test_fixture();
    let iso = |code: &[u8; 2]| u16::from_le_bytes(*code);
    let czech = schedule(tables, iso(b"CZ"), PEAL_LW_DBA, false).unwrap();
    assert!((czech.events_per_day[0] - (2.0 + 1.0 / 7.0)).abs() < 1e-12);
    assert_eq!(czech.events_per_day[1..], [0.0, 1.0]);
    let (sound, duty, ringing) = event_emission(&czech, BELL_SPECTRUM);
    assert!((duty[0] - (360.0 + 450.0 / 7.0) / 43_200.0).abs() < 1e-12);
    assert!((ringing - PEAL_LW_DBA).abs() < 1e-9);
    // 424 s of a 114 dB(A) peal in 12 hours: a mean of 114 + 10 lg(424.3 / 43,200) = 93.9.
    assert!((sound.day_dba - 93.92).abs() < 0.01, "{}", sound.day_dba);
    assert_eq!(sound.evening_offset_db, f64::NEG_INFINITY);
    let german = schedule(tables, iso(b"DE"), PEAL_LW_DBA, false).unwrap();
    assert!((german.events_per_day[1] - 16.0).abs() < 1e-12 && german.events_per_day[2] == 1.0);
    let swiss = schedule(tables, iso(b"CH"), PEAL_LW_DBA, false).unwrap();
    assert!((swiss.events_per_day[2] - 24.0).abs() < 1e-12);
    let serbian = schedule(tables, iso(b"RS"), PEAL_LW_DBA, true).unwrap();
    assert_eq!(serbian.events_per_day, [2.0 / 7.0, 0.0, 0.0]);
    let cypriot = schedule(tables, iso(b"CY"), PEAL_LW_DBA, true).unwrap();
    assert_eq!(
        cypriot.events_per_day, serbian.events_per_day,
        "Cyprus rings, Orthodox"
    );
    assert!(schedule(tables, iso(b"US"), PEAL_LW_DBA, false).is_none());
    assert_eq!(bell_height_m(SiteKind::Church, 8.0), 15.0);
    assert_eq!(bell_height_m(SiteKind::BellTower, 0.0), 6.0);
}

/// A church node and its bell tower 30 m away ring once, from the tower's host building; an
/// untagged church in Greece rings as an Orthodox one; a chapel and a mosque do not ring.
#[test]
fn a_church_and_its_tower_ring_once_by_their_countrys_rite() {
    let site = |lon: f64, kind: SiteKind, religion: Religion| WorshipSite {
        lat: 50.0,
        lon,
        religion,
        kind,
        height_m: 0.0,
        denomination: Denomination::Untagged,
    };
    let sites = [
        site(14.0, SiteKind::Church, Religion::Christian),
        site(14.0004, SiteKind::BellTower, Religion::Unknown),
        site(14.01, SiteKind::Chapel, Religion::Christian),
        site(14.02, SiteKind::Other, Religion::Muslim),
    ];
    let hosts = [Host {
        centre: (50.0, 14.0001),
        height_m: 20.0,
        footprint_id: 7,
        name: "St Nicholas".into(),
        worship: true,
        group_key: 70,
    }];
    let tables = SourceTables::test_fixture();
    let iso = |code: &[u8; 2]| u16::from_le_bytes(*code);
    let refs: Vec<&WorshipSite> = sites.iter().collect();
    let here = (&refs[..], sites[0].square());
    let mut out = Vec::new();
    assert_eq!(convert_bells(tables, here, &hosts, iso(b"CZ"), &mut out), 1);
    let display = serde_json::Value::from(out[0].attribute.display.clone()).to_string();
    assert!(
        display.starts_with(r#"["St Nicholas","church_bells",15.0"#),
        "{display}"
    );
    assert!(display.contains("[2.14,0.0,1.0]"), "{display}");
    out.clear();
    assert_eq!(convert_bells(tables, here, &hosts, iso(b"GR"), &mut out), 1);
    let display = serde_json::Value::from(out[0].attribute.display.clone()).to_string();
    assert!(display.contains("[0.29,0.0,0.0]"), "{display}");
    // A church and its tower 1.4 m apart across a square's edge (14.0625 E) ring once, from
    // the tower's square.
    let edge = [
        site(14.06249, SiteKind::Church, Religion::Christian),
        site(14.06251, SiteKind::BellTower, Religion::Unknown),
    ];
    let refs: Vec<&WorshipSite> = edge.iter().collect();
    let (west, east) = (edge[0].square(), edge[1].square());
    assert_ne!(west, east);
    out.clear();
    assert_eq!(
        convert_bells(tables, (&refs, west), &[], iso(b"CZ"), &mut out),
        0
    );
    assert_eq!(
        convert_bells(tables, (&refs, east), &[], iso(b"CZ"), &mut out),
        1
    );
}
