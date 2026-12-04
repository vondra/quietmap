//! A square's cross-sections: the running tracks of one line abreast at each point, by the corridor
//! partition's gates and correspondence (`parallel_geometry::beside_m`), closed over tracks abreast
//! of each other and cut wherever their set changes, so every track of a cross-section counts the
//! same set and a line's count shared over it sums to the line's count.
use super::parallel_geometry::{LineTags, beside_m, foot_fraction, line_gate};
use std::collections::{HashMap, HashSet, VecDeque};

/// Cuts closer together than this along a track are one.
const CUT_TOLERANCE_M: f64 = 0.5;
/// Rounds of carrying cuts from track to track; a chain of tracks abreast is rarely longer.
const CUT_ROUNDS: usize = 8;

/// A running track's straight segment in metres and the tags that tell its line.
pub(super) struct LineSegment<'a> {
    pub ends: [[f64; 2]; 2],
    pub tags: LineTags<'a>,
}

/// Another segment beside one: which, the stretch of this one it runs beside, and the map from a
/// fraction of this one to the other's fraction at its foot.
struct Beside {
    other: usize,
    range: [f64; 2],
    map: [f64; 2],
}

fn length(segment: &LineSegment) -> f64 {
    let [a, b] = segment.ends;
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// For each segment, the segments beside it within their line's gate, in index order.
fn besides(segments: &[Option<LineSegment>]) -> Vec<Vec<Beside>> {
    const CELL_M: f64 = 50.0;
    let cell = |value: f64| (value / CELL_M).floor() as i64;
    let bounds = |segment: &LineSegment| {
        let [a, b] = segment.ends;
        (
            cell(a[0].min(b[0]))..=cell(a[0].max(b[0])),
            cell(a[1].min(b[1]))..=cell(a[1].max(b[1])),
        )
    };
    let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        let Some(segment) = segment else { continue };
        let (xs, ys) = bounds(segment);
        for x in xs {
            for y in ys.clone() {
                cells.entry((x, y)).or_default().push(index);
            }
        }
    }
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            let Some(segment) = segment else {
                return Vec::new();
            };
            let (xs, ys) = bounds(segment);
            let mut near: Vec<usize> = (xs.start() - 1..=xs.end() + 1)
                .flat_map(|x| (ys.start() - 1..=ys.end() + 1).map(move |y| (x, y)))
                .filter_map(|key| cells.get(&key))
                .flatten()
                .copied()
                .filter(|&other| other != index)
                .collect();
            near.sort_unstable();
            near.dedup();
            near.into_iter()
                .filter_map(|other| {
                    let beside = segments[other].as_ref()?;
                    let gate = line_gate(segment.tags, beside.tags)?;
                    let (range, map) = beside_m(segment.ends, beside.ends, gate)?;
                    Some(Beside { other, range, map })
                })
                .collect()
        })
        .collect()
}

/// The fractions of each segment where the set of tracks abreast of it changes: where a track
/// beside it begins or ends, and where one beside a track beside it does, carried from track to
/// track until no new cut appears (a third track beside the second cuts the first there too).
pub(super) fn partition_cuts(segments: &[Option<LineSegment>]) -> Vec<Vec<f64>> {
    let besides = besides(segments);
    let tolerance: Vec<f64> = segments
        .iter()
        .map(|segment| {
            segment
                .as_ref()
                .map_or(1.0, |segment| CUT_TOLERANCE_M / length(segment).max(1e-9))
        })
        .collect();
    let mut cuts: Vec<Vec<f64>> = vec![Vec::new(); segments.len()];
    let add = |cuts: &mut Vec<Vec<f64>>, at: usize, cut: f64| -> bool {
        let tolerance = tolerance[at];
        if cut <= tolerance
            || cut >= 1.0 - tolerance
            || cuts[at].iter().any(|old| (old - cut).abs() < tolerance)
        {
            return false;
        }
        cuts[at].push(cut);
        true
    };
    for (index, list) in besides.iter().enumerate() {
        for beside in list {
            for cut in beside.range {
                add(&mut cuts, index, cut);
            }
        }
    }
    for _ in 0..CUT_ROUNDS {
        let mut added = false;
        for (index, list) in besides.iter().enumerate() {
            for beside in list {
                let carried: Vec<f64> = cuts[index]
                    .iter()
                    .filter(|&&cut| beside.range[0] < cut && cut < beside.range[1])
                    .map(|&cut| foot_fraction(beside.map, cut))
                    .collect();
                for cut in carried {
                    added |= add(&mut cuts, beside.other, cut);
                }
            }
        }
        if !added {
            break;
        }
    }
    for list in &mut cuts {
        list.sort_by(f64::total_cmp);
    }
    cuts
}

/// Which physical track each segment is part of: segments meeting at an end no third segment
/// meets continue one track (a way split, a cut), segments at a switch are tracks of their own.
fn physical_tracks(segments: &[Option<LineSegment>]) -> Vec<usize> {
    let mut ends: HashMap<[u64; 2], Vec<usize>> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        if let Some(segment) = segment {
            for end in segment.ends {
                ends.entry(end.map(f64::to_bits)).or_default().push(index);
            }
        }
    }
    let mut chain: Vec<usize> = (0..segments.len()).collect();
    fn root(chain: &mut [usize], mut at: usize) -> usize {
        while chain[at] != at {
            chain[at] = chain[chain[at]];
            at = chain[at];
        }
        at
    }
    for meeting in ends.values() {
        if let [a, b] = meeting[..] {
            let (ra, rb) = (root(&mut chain, a), root(&mut chain, b));
            chain[ra.max(rb)] = ra.min(rb);
        }
    }
    (0..segments.len())
        .map(|index| root(&mut chain, index))
        .collect()
}

/// Each segment's cross-section at its middle: itself and every track reached from it through
/// tracks abreast of each other, one segment a physical track (`physical_tracks`, each way along
/// the segment, so a hairpin's two arms count twice), each found at the point the middle maps to.
pub(super) fn cross_sections(segments: &[Option<LineSegment>]) -> Vec<Vec<usize>> {
    let besides = besides(segments);
    let physical = physical_tracks(segments);
    let direction = |segment: &LineSegment| {
        let [a, b] = segment.ends;
        [b[0] - a[0], b[1] - a[1]]
    };
    (0..segments.len())
        .map(|index| {
            let mut members = vec![index];
            let Some(own) = segments[index].as_ref() else {
                return members;
            };
            let heading = direction(own);
            let track = |at: usize, segment: &LineSegment| {
                let along = direction(segment);
                (
                    physical[at],
                    along[0] * heading[0] + along[1] * heading[1] >= 0.0,
                )
            };
            let mut seen = HashSet::from([track(index, own)]);
            let mut queue = VecDeque::from([(index, 0.5)]);
            while let Some((at, fraction)) = queue.pop_front() {
                for beside in &besides[at] {
                    if fraction < beside.range[0] || fraction > beside.range[1] {
                        continue;
                    }
                    let other = segments[beside.other].as_ref().unwrap();
                    if seen.insert(track(beside.other, other)) {
                        members.push(beside.other);
                        queue.push_back((beside.other, foot_fraction(beside.map, fraction)));
                    }
                }
            }
            members[1..].sort_unstable();
            members
        })
        .collect()
}
