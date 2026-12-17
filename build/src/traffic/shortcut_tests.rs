//! Tests for `shortcut`.

use super::*;

fn row(ends: [u32; 2], length_m: f64, kind: &str) -> ShortcutRow {
    ShortcutRow {
        ends,
        length_m,
        direction: if kind.ends_with('>') { 1 } else { 0 },
        local: kind.starts_with('l'),
        main: kind.starts_with('m'),
    }
}

/// Two main roads meet at a corner 0 (0-1 and 0-2, 400 m each); a street 1-3-2 cuts the corner
/// in 300 m: a shortcut. A crescent 1-6-7 from 1 to the main road's point 7, 100 m on, is longer
/// than the main road: no shortcut; nor a cul-de-sac 3-8, nor a way against a one-way street.
#[test]
fn a_street_cutting_a_corner_between_main_roads_is_a_shortcut_and_a_crescent_is_not() {
    let rows = vec![
        row([0, 1], 400.0, "m"),
        row([0, 2], 400.0, "m"),
        row([1, 3], 150.0, "l"),
        row([3, 2], 150.0, "l"),
        row([3, 8], 80.0, "l"),
        row([1, 7], 100.0, "m"),
        row([1, 6], 80.0, "l"),
        row([6, 7], 80.0, "l"),
    ];
    let shortcut = shortcut_rows(&rows, 9);
    assert_eq!(
        shortcut,
        [false, false, true, true, false, false, false, false]
    );
    // One way from 2 to 3 to 1 only: still a shortcut from 2 to 1; the wrong way, none.
    let mut one_way = rows;
    one_way[2] = row([3, 1], 150.0, "l>");
    one_way[3] = row([2, 3], 150.0, "l>");
    assert!(shortcut_rows(&one_way, 9)[2]);
    one_way[2] = row([1, 3], 150.0, "l>");
    assert!(!shortcut_rows(&one_way, 9).iter().any(|&s| s));
}

/// A street residents only may drive (or by permission) is never one, nor the way through it; nor
/// a way that would have to leave by a one-way main road leading in, entered where one leads out.
#[test]
fn a_street_closed_to_through_traffic_is_no_shortcut() {
    let mut rows = vec![
        row([0, 1], 400.0, "m"),
        row([0, 2], 400.0, "m"),
        row([1, 3], 150.0, "l"),
        row([3, 2], 150.0, "l"),
    ];
    rows[3].local = false;
    assert!(!shortcut_rows(&rows, 4).iter().any(|&s| s));
    let one_way_mains = vec![
        row([1, 0], 400.0, "m>"),
        row([0, 2], 400.0, "m>"),
        row([1, 3], 150.0, "l>"),
        row([3, 2], 150.0, "l>"),
    ];
    assert!(!shortcut_rows(&one_way_mains, 4).iter().any(|&s| s));
}
