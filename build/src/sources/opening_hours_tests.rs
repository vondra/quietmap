//! Tests for `opening_hours`.

use super::*;

fn open(week: &WeekHours, day: usize) -> Vec<usize> {
    (0..24).filter(|&hour| week[day][hour]).collect()
}

#[test]
fn common_values_read_as_their_hours() {
    let bar = parse("Mo-Th 18:00-02:00; Fr-Sa 18:00-03:00; Su off").unwrap();
    assert_eq!(open(&bar, 0), [18, 19, 20, 21, 22, 23]);
    assert_eq!(
        open(&bar, 1),
        [0, 1, 18, 19, 20, 21, 22, 23],
        "Monday's night runs on"
    );
    assert_eq!(open(&bar, 5), [0, 1, 2, 18, 19, 20, 21, 22, 23]);
    assert_eq!(
        open(&bar, 6),
        [0, 1, 2],
        "Saturday's night into a closed Sunday"
    );
    let restaurant = parse("Tu-Su 12:00-15:00, 19:00-23:00").unwrap();
    assert!(open(&restaurant, 0).is_empty());
    assert_eq!(open(&restaurant, 2), [12, 13, 14, 19, 20, 21, 22]);
    assert_eq!(parse("24/7").unwrap(), [[true; 24]; 7]);
    let shop = parse("09:00-18:00").unwrap();
    assert_eq!(open(&shop, 6), (9..18).collect::<Vec<_>>());
    let replaced = parse("Mo-Su 10:00-22:00; Su 12:00-20:00").unwrap();
    assert_eq!(open(&replaced, 6), (12..20).collect::<Vec<_>>());
}

#[test]
fn unreadable_values_keep_the_defaults() {
    for value in [
        "",
        "Oct-Apr: Mo-Su 10:00-18:00",
        "sunrise-sunset",
        "Mo-Fr 9-17",
        "PH off",
    ] {
        assert!(parse(value).is_none(), "{value}");
    }
    // A holiday rule beside readable ones is left out; a bare closure shuts the week.
    let bar = parse("Mo-Sa 18:00-02:00; PH off").unwrap();
    assert!(bar[0][20] && !bar[6][20]);
    assert_eq!(parse("closed").unwrap(), [[false; 24]; 7]);
}
