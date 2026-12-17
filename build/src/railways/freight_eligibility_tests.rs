//! Tests for `freight_eligibility`.

use super::*;
use std::sync::Arc;

/// Passenger-only tracks take no guessed freight at any speed; freight and mixed tracks always
/// do; untagged tracks take guessed freight only below 250 km/h.
#[test]
fn takes_guessed_freight_handles_every_traffic_mode_and_speed() {
    assert!(!takes_guessed_freight(160.0, 1));
    assert!(!takes_guessed_freight(0.0, 1));
    assert!(!takes_guessed_freight(250.0, 1));
    assert!(!takes_guessed_freight(250.0, 0));
    assert!(!takes_guessed_freight(285.0, 0));
    assert!(takes_guessed_freight(249.0, 0));
    assert!(takes_guessed_freight(160.0, 0));
    assert!(takes_guessed_freight(280.0, 2));
    assert!(takes_guessed_freight(280.0, 3));
    assert!(takes_guessed_freight(160.0, 2));
    assert!(takes_guessed_freight(160.0, 3));
}

/// Preparation, national fit and source emission share the exact same high-speed line speed
/// and eligibility on nullable `name`/`ref` columns and on curved splits: a curved piece split
/// into two shorter chords with longer total chord length shifts the median across 250 km/h
/// identically when preparation measures expanded child chords.
#[test]
fn nullable_strings_and_split_curved_chords_agree_across_stages() {
    // One straight 200 km/h piece (length 1100 in z30) vs a 300 km/h curve whose unsplit
    // chord is 1000 (< 1100 -> median 200) while its two split chords sum to 2 * 707 = 1414
    // (> 1100 -> median 300).
    let mut unsplit = HighSpeedSpeedAccumulator::default();
    unsplit.push(true, 200, "CurveLine", "", [(0, 0), (1100, 0)]);
    unsplit.push(true, 300, "CurveLine", "", [(1100, 0), (2100, 0)]);
    assert_eq!(unsplit.finish().get("CurveLine", ""), Some(200.0));

    let batch = RecordBatch::try_from_iter([
        (
            "start_gx",
            Arc::new(Int32Array::from(vec![0, 1100, 1600, 3000])) as _,
        ),
        (
            "start_gy",
            Arc::new(Int32Array::from(vec![0, 0, 500, 0])) as _,
        ),
        (
            "end_gx",
            Arc::new(Int32Array::from(vec![1100, 1600, 2100, 4000])) as _,
        ),
        (
            "end_gy",
            Arc::new(Int32Array::from(vec![0, 500, 0, 0])) as _,
        ),
        (
            "maxspeed",
            Arc::new(UInt16Array::from(vec![200, 300, 300, 160])) as _,
        ),
        (
            "highspeed",
            Arc::new(BooleanArray::from(vec![true, true, true, false])) as _,
        ),
        (
            "name",
            Arc::new(StringArray::from(vec![
                Some("CurveLine"),
                Some("CurveLine"),
                Some("CurveLine"),
                None,
            ])) as _,
        ),
        (
            "ref",
            Arc::new(StringArray::from(vec![None::<&str>, None, None, None])) as _,
        ),
        (
            "traffic_mode",
            Arc::new(UInt8Array::from(vec![0, 0, 0, 1])) as _,
        ),
    ])
    .unwrap();
    let eligibility = table_freight_eligibility(&[batch]).unwrap();
    assert_eq!(
        eligibility.line_speed,
        [Some(300.0), Some(300.0), Some(300.0), None]
    );
    assert_eq!(eligibility.takes_freight, [false, false, false, false]);
}

/// Ordinary lines, named high-speed lines (including slower station approaches and unposted
/// pieces), mixed high-speed lines, unnamed high-speed lines and passenger-only lines.
#[test]
fn the_fit_and_the_emitter_share_which_rows_take_guessed_freight() {
    let rows = [
        (160, false, "", 0, 900),
        (300, true, "LGV", 0, 900),
        (120, true, "LGV", 0, 100),
        (0, true, "LGV", 0, 900),
        (280, true, "Mixed", 3, 900),
        (0, true, "", 0, 900),
        (160, false, "Suburban", 1, 900),
    ];
    let x: Vec<i32> = (0..rows.len() as i32).map(|i| i * 1000).collect();
    let batch = RecordBatch::try_from_iter([
        ("start_gx", Arc::new(Int32Array::from(x.clone())) as _),
        (
            "start_gy",
            Arc::new(Int32Array::from(vec![0; rows.len()])) as _,
        ),
        (
            "end_gx",
            Arc::new(Int32Array::from(
                x.iter().zip(rows).map(|(x, r)| x + r.4).collect::<Vec<_>>(),
            )) as _,
        ),
        (
            "end_gy",
            Arc::new(Int32Array::from(vec![0; rows.len()])) as _,
        ),
        (
            "maxspeed",
            Arc::new(UInt16Array::from_iter_values(rows.map(|r| r.0))) as _,
        ),
        (
            "highspeed",
            Arc::new(BooleanArray::from(rows.map(|r| r.1).to_vec())) as _,
        ),
        (
            "name",
            Arc::new(StringArray::from(rows.map(|r| r.2).to_vec())) as _,
        ),
        (
            "ref",
            Arc::new(StringArray::from(vec![""; rows.len()])) as _,
        ),
        (
            "traffic_mode",
            Arc::new(UInt8Array::from_iter_values(rows.map(|r| r.3))) as _,
        ),
    ])
    .unwrap();
    let eligibility = table_freight_eligibility(&[batch]).unwrap();
    assert_eq!(
        eligibility.takes_freight,
        [true, false, false, false, true, true, false]
    );
}
