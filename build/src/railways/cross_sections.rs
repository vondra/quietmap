//! A square's cross-sections: the running tracks of one line abreast at each point, by the corridor
//! partition's gates and correspondence (`parallel_geometry::beside_m`), closed over tracks abreast
//! of each other and cut wherever their set changes, so every track of a cross-section counts the
//! same set and a line's count shared over it sums to the line's count.
use super::parallel_geometry::{LineTags, beside_m, foot_fraction, line_gate};
use std::collections::{HashMap, VecDeque};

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

/// The tracks of `index`'s cross-section at `fraction` of it: itself and every track reached from
/// it through tracks abreast of each other, one segment a physical track (`physical_tracks`, each
/// way along the segment, so a hairpin's two arms count twice), each found at the point `fraction`
/// maps to; the segments, and the physical tracks with their way along `index`.
fn section_at(
    segments: &[Option<LineSegment>],
    besides: &[Vec<Beside>],
    physical: &[usize],
    index: usize,
    fraction: f64,
) -> (Vec<usize>, Vec<(usize, bool)>) {
    let Some(own) = segments[index].as_ref() else {
        return (vec![index], Vec::new());
    };
    let direction = |segment: &LineSegment| {
        let [a, b] = segment.ends;
        [b[0] - a[0], b[1] - a[1]]
    };
    let heading = direction(own);
    let track = |at: usize| {
        let along = direction(segments[at].as_ref().unwrap());
        (
            physical[at],
            along[0] * heading[0] + along[1] * heading[1] >= 0.0,
        )
    };
    let mut members = vec![index];
    let mut seen = vec![track(index)];
    let mut queue = VecDeque::from([(index, fraction)]);
    while let Some((at, fraction)) = queue.pop_front() {
        for beside in &besides[at] {
            if fraction < beside.range[0] || fraction > beside.range[1] {
                continue;
            }
            let key = track(beside.other);
            if !seen.contains(&key) {
                seen.push(key);
                members.push(beside.other);
                queue.push_back((beside.other, foot_fraction(beside.map, fraction)));
            }
        }
    }
    members[1..].sort_unstable();
    seen.sort_unstable();
    (members, seen)
}

/// The fractions of each segment where the set of its line's physical tracks abreast changes:
/// where a track beside it, or beside a track beside it, begins or ends. The candidates, the ends
/// of every stretch beside a segment carried from track to track until none is new, are kept only
/// where the set differs on their two sides, so a twin's way split or a cut adds no row.
pub(super) fn partition_cuts(segments: &[Option<LineSegment>]) -> Vec<Vec<f64>> {
    let besides = besides(segments);
    let physical = physical_tracks(segments);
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
    for (index, list) in cuts.iter_mut().enumerate() {
        let half = 0.5 * tolerance[index];
        list.retain(|&cut| {
            section_at(segments, &besides, &physical, index, cut - half).1
                != section_at(segments, &besides, &physical, index, cut + half).1
        });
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

/// Each segment's cross-section at its middle (`section_at`).
pub(super) fn cross_sections(segments: &[Option<LineSegment>]) -> Vec<Vec<usize>> {
    let besides = besides(segments);
    let physical = physical_tracks(segments);
    (0..segments.len())
        .map(|index| section_at(segments, &besides, &physical, index, 0.5).0)
        .collect()
}
