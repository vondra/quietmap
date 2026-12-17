//! Tests for `decks`.

use super::*;

/// z30 rows on the equator, 10,000 cells (373 m) a step.
const EQUATOR: i32 = 1 << 29;
const STEP: i32 = 10_000;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

fn row(from: i32, to: i32) -> RowEnds {
    [from * STEP, EQUATOR, to * STEP, EQUATOR]
}

/// Approaches at every listed step.
fn approaches(steps: &[i32]) -> HashSet<Place> {
    steps.iter().map(|&step| (step * STEP, EQUATOR)).collect()
}

/// A valley 50 m deep under a deck of three rows, its abutments at 300 m and 330 m, the middle
/// row repeated by a second row the other way round: the deck runs straight between them.
#[test]
fn a_span_runs_straight_between_its_abutments() {
    let ground = |(x, _): Place| {
        Some(if x <= STEP {
            300.0
        } else if x >= 4 * STEP {
            330.0
        } else {
            250.0
        })
    };
    let rows = [row(1, 2), row(2, 3), row(3, 2), row(3, 4)];
    let (decks, counts) = deck_altitudes(&rows, &approaches(&[1, 4]), &ground, &|_| true);
    assert!(close(decks[&rows[0]][0], 300.0) && close(decks[&rows[3]][1], 330.0));
    assert!(close(decks[&rows[0]][1], 310.0), "{:?}", decks[&rows[0]]);
    assert!(close(decks[&rows[1]][1], 320.0) && close(decks[&rows[2]][0], 320.0));
    assert_eq!((counts.decks, counts.rows), (1, 4));
}

/// A Y of three spans, a span whose end meets no approach (cut, or a gap in the data) and one
/// over the sea with no terrain at its ends: all stay on the ground, each counted.
#[test]
fn groups_that_are_not_two_ended_paths_stay_on_the_ground() {
    let ground = |(x, _): Place| (x < 10 * STEP).then_some(300.0);
    let spur = [2 * STEP, EQUATOR, 2 * STEP, EQUATOR + STEP];
    let rows = [row(0, 2), row(2, 4), spur, row(6, 7), row(20, 21)];
    let (decks, counts) =
        deck_altitudes(&rows, &approaches(&[0, 4, 6, 20, 21]), &ground, &|_| true);
    assert!(decks.is_empty(), "{decks:?}");
    assert_eq!(
        counts,
        DeckCounts {
            branched_or_closed: 1,
            without_approach: 1,
            without_terrain: 1,
            ..DeckCounts::default()
        }
    );
}
