//! Runs of rows that meet end to end where no third row meets them: nothing enters or leaves
//! between them, so a run carries one traffic, its length-weighted median row's. Railways join the
//! rows of one kind where no third row of that kind meets (no switch); roads join counted rows of
//! one direction where no other road of any class meets (no junction).

use std::collections::HashMap;

/// A row as a run sees it: the rows it counts at its ends (`meets`: rows meet where they share
/// this group and an end), whether and as what it joins a run (`joins`: rows of one value join;
/// `None` meets but never joins), its ends (z30), its length (m) and its traffic.
#[derive(Clone, Copy, Debug)]
pub struct RunRow {
    pub meets: u8,
    pub joins: Option<u8>,
    pub ends: [(i32, i32); 2],
    pub length_m: f64,
    pub value: f64,
}

/// Partition rows into runs: rows join where exactly two rows of their `meets` group share an end
/// and both join as the same value. Runs stop at the square's edge.
pub fn run_groups(rows: &[RunRow]) -> Vec<Vec<usize>> {
    fn root(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }
    let mut at: HashMap<((i32, i32), u8), Vec<usize>> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        for end in row.ends {
            at.entry((end, row.meets)).or_default().push(index);
        }
    }
    let mut parent: Vec<usize> = (0..rows.len()).collect();
    for meeting in at.values() {
        if let [a, b] = meeting[..]
            && a != b
            && rows[a].joins.is_some()
            && rows[a].joins == rows[b].joins
        {
            let (a, b) = (root(&mut parent, a), root(&mut parent, b));
            parent[a] = b;
        }
    }
    let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
    for index in 0..rows.len() {
        runs.entry(root(&mut parent, index))
            .or_default()
            .push(index);
    }
    runs.into_values().collect()
}

/// The row index in `members` at the length-weighted median of `value` (ties broken by row index).
pub fn length_weighted_median(
    members: &mut [usize],
    length_m: impl Fn(usize) -> f64,
    value: impl Fn(usize) -> f64,
) -> usize {
    members.sort_by(|&a, &b| value(a).total_cmp(&value(b)).then(a.cmp(&b)));
    let half = members.iter().map(|&index| length_m(index)).sum::<f64>() / 2.0;
    let mut length = 0.0;
    members
        .iter()
        .copied()
        .find(|&index| {
            length += length_m(index);
            length >= half
        })
        .unwrap_or(members[0])
}

/// For every row the index of its run's length-weighted median row by value (a row that joins no
/// run is its own). Rows join where exactly two rows of their `meets` group share an end and both
/// join as the same value. Runs stop at the square's edge.
pub fn run_medians(rows: &[RunRow]) -> Vec<usize> {
    let mut median_of = vec![0; rows.len()];
    for mut members in run_groups(rows) {
        let median = length_weighted_median(
            &mut members,
            |index| rows[index].length_m,
            |index| rows[index].value,
        );
        for index in members {
            median_of[index] = median;
        }
    }
    median_of
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
