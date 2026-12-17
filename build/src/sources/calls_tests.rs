//! Tests for `calls`.

use super::*;
use crate::sources::events::{NIGHT, event_emission};
use crate::sources::worship::Denomination;

fn iso(code: &[u8; 2]) -> u16 {
    u16::from_le_bytes(*code)
}

/// Istanbul's mosque calls five times a day, Fajr at night, plus Friday's and Thursday's sala;
/// Riyadh's adds the iqamas at a third of the power; Jakarta's recites before its calls;
/// Kigali's has no dawn call; Beijing's and Cologne's (no minaret) are silent outside.
#[test]
fn calls_follow_their_countrys_rules() {
    let tables = SourceTables::test_fixture();
    let istanbul = schedule(tables, iso(b"TR"), 41.0082, 28.9784).unwrap();
    let total: f64 = istanbul.events_per_day.iter().sum();
    assert!((total - (5.0 + 2.0 / 7.0)).abs() < 1e-9, "{total}");
    assert!((istanbul.events_per_day[NIGHT] - 1.0).abs() < 1e-9);
    let (sound, duty, calling) = event_emission(&istanbul, HORN_SPECTRUM);
    assert!((calling - 118.0).abs() < 1e-9);
    // Fajr's 204 s in the 8 night hours: 118 + 10 lg(204 / 28,800) = 96.5 dB(A) on average.
    assert!((sound.day_dba + sound.night_offset_db - 96.5).abs() < 0.05);
    assert!((duty[NIGHT] - 204.0 / 28_800.0).abs() < 1e-9);
    let riyadh = schedule(tables, iso(b"SA"), 24.7136, 46.6753).unwrap();
    assert!((riyadh.events_per_day.iter().sum::<f64>() - 10.0).abs() < 1e-9);
    assert!((event_emission(&riyadh, HORN_SPECTRUM).2 - 113.0).abs() < 1e-9);
    let jakarta = schedule(tables, iso(b"ID"), -6.2, 106.85).unwrap();
    assert!((jakarta.seconds[NIGHT] - (840.0)).abs() < 1e-9);
    let kigali = schedule(tables, iso(b"RW"), -1.95, 30.06).unwrap();
    assert_eq!(kigali.events_per_day[NIGHT], 0.0);
    assert!(schedule(tables, iso(b"CN"), 39.9, 116.4).is_none());
    let cologne = schedule(tables, iso(b"DE"), 50.94, 6.96).unwrap();
    assert_eq!(cologne.events_per_day, [1.0 / 7.0, 0.0, 0.0]);
}

/// A mosque's node and building call once from its minaret, three quarters up its 40 m; in
/// Germany a mosque without a minaret is silent.
#[test]
fn a_mosque_calls_once_from_its_minaret() {
    let tables = SourceTables::test_fixture();
    let site = |lon: f64, kind: SiteKind, height_m: f64| WorshipSite {
        lat: 41.0,
        lon,
        religion: Religion::Muslim,
        kind,
        height_m,
        denomination: Denomination::Untagged,
    };
    let sites = [
        site(29.0, SiteKind::Other, 0.0),
        site(29.0001, SiteKind::Other, 0.0),
        site(29.0003, SiteKind::Minaret, 40.0),
    ];
    let hosts = [Host {
        centre: (41.0, 29.0001),
        height_m: 12.0,
        footprint_id: 9,
        name: "Yeni Cami".into(),
        worship: true,
        group_key: 90,
    }];
    let refs: Vec<&WorshipSite> = sites.iter().collect();
    let square = sites[0].square();
    let mut out = Vec::new();
    assert_eq!(
        convert_calls(tables, (&refs, square), &hosts, iso(b"TR"), &mut out),
        1
    );
    let display = serde_json::Value::from(out[0].attribute.display.clone()).to_string();
    assert!(
        display.starts_with(r#"["Yeni Cami","call_to_prayer",30.0"#),
        "{display}"
    );
    out.clear();
    assert_eq!(
        convert_calls(tables, (&refs[..2], square), &hosts, iso(b"DE"), &mut out),
        0
    );
    assert_eq!(horn_height_m(tables, *b"ID", 0.0, 4.0), 10.0);
    assert_eq!(horn_height_m(tables, *b"EG", 0.0, 20.0), 22.0);
}
