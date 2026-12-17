//! Tests for `rings`.

use super::*;

/// A square with a square hole, and a second outline overlapping it: a position in the hole is
/// only the second's, one outside both is none's.
/// An outline across the antimeridian holds nothing, the long way round included.
#[test]
fn an_outline_across_the_antimeridian_holds_nothing() {
    let world = 1 << 30;
    let mut index = RingIndex::default();
    index.add(
        3,
        vec![vec![vec![
            (world - 100, 0),
            (100, 0),
            (100, 100),
            (world - 100, 100),
        ]]],
    );
    for position in [(50, 50), (world - 50, 50), (1 << 29, 50)] {
        assert_eq!(index.containing(position), None);
    }
}

#[test]
fn a_position_is_held_by_the_outline_around_it_and_not_by_a_hole() {
    let mut index = RingIndex::default();
    let square = |low: i32, high: i32| vec![(low, low), (high, low), (high, high), (low, high)];
    index.add(7, vec![vec![square(0, 100), square(40, 60)]]);
    index.add(9, vec![vec![square(50, 200)]]);
    assert_eq!(index.containing((10, 10)), Some(7));
    assert_eq!(index.containing((45, 45)), None);
    assert_eq!(index.containing((55, 55)), Some(9));
    assert_eq!(index.containing((150, 150)), Some(9));
    assert_eq!(index.containing((300, 10)), None);
    assert_eq!(index.containing((-1, 50)), None);
}
