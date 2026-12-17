//! Tests for `junctions`.

use super::{JunctionCensus, MAX_NODE_ID};
use rayon::prelude::*;

#[test]
fn parallel_reference_census_preserves_only_repeated_exact_ids() {
    let census = JunctionCensus::new().unwrap();
    let ways = [vec![1, 63, 64], vec![2, 63, 3], vec![4, 65, 66, 65, 5]];
    ways.par_iter().for_each(|ids| {
        for &id in ids {
            census.record(id);
        }
    });
    // Exercise concurrent repeats of the same bit and the adjacent word.
    (0..1024).into_par_iter().for_each(|_| census.record(64));
    census.record(-1);
    census.record(MAX_NODE_ID as i64);
    assert_eq!(census.count(), 3);
    let protected = census.finish();
    for id in [63, 64, 65] {
        assert!(protected.contains(id));
    }
    for id in [-1, 0, 1, 2, 3, 4, 5, 66, MAX_NODE_ID as i64] {
        assert!(!protected.contains(id));
    }
}

#[test]
fn node_id_set_counts_unique_ids_only() {
    let set = super::NodeIdSet::new().unwrap();
    set.insert(1);
    set.insert(1);
    set.insert(2);
    set.insert(-1);
    assert_eq!(set.count(), 2);
    let bits = set.finish();
    assert!(bits.contains(1));
    assert!(bits.contains(2));
    assert!(!bits.contains(-1));
}
