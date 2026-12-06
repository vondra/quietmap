//! A square's cross-sections: the running tracks of one line abreast at each point, by the corridor
//! partition's gates and correspondence (`parallel_geometry::beside_m`), closed over tracks abreast
//! of each other and cut wherever their set changes or a claim on one of them ends, so every track
//! of a cross-section counts the same set and a line's count shared over it sums to the line's
//! count; and the same line's turnouts beside them, cut where they leave the line's gate.
use super::parallel_geometry::{LineTags, beside_m, foot_fraction, line_gate};
use std::collections::{HashMap, HashSet, VecDeque};

/// Cuts closer together than this along a track are one.
const CUT_TOLERANCE_M: f64 = 0.5;

/// A physical track and whether it runs along a reference segment there (`OrientedTracks`).
type TrackKey = (usize, bool);
/// Segments of a cross-section or its closure, each at the fraction of it the section stands at.
type Members = Vec<(usize, f64)>;
/// Pairs of physical tracks meeting at a switch, the lower root first.
type Junctions = HashSet<(usize, usize)>;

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

/// Segments by the 50 m cells their bounding boxes cover, to find the segments near one, one at a
/// time: all the lists at once held a station's square's every pair of neighbours and took
/// France's batch from 18 to over 40 GB (review of 2026-12-05).
struct SegmentCells {
    cells: HashMap<(i64, i64), Vec<usize>>,
}

const CELL_M: f64 = 50.0;

fn cell_of(value: f64) -> i64 {
    (value / CELL_M).floor() as i64
}

/// The cells a segment's bounding box covers, by x and by y.
fn cell_bounds(
    segment: &LineSegment,
) -> (std::ops::RangeInclusive<i64>, std::ops::RangeInclusive<i64>) {
    let [a, b] = segment.ends;
    (
        cell_of(a[0].min(b[0]))..=cell_of(a[0].max(b[0])),
        cell_of(a[1].min(b[1]))..=cell_of(a[1].max(b[1])),
    )
}

impl SegmentCells {
    fn new(segments: &[Option<LineSegment>]) -> Self {
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (index, segment) in segments.iter().enumerate() {
            let Some(segment) = segment else { continue };
            let (xs, ys) = cell_bounds(segment);
            for x in xs {
                for y in ys.clone() {
                    cells.entry((x, y)).or_default().push(index);
                }
            }
        }
        Self { cells }
    }

    /// The other segments in the cells around `index`'s, in index order.
    fn near(&self, segments: &[Option<LineSegment>], index: usize) -> Vec<usize> {
        let Some(segment) = segments[index].as_ref() else {
            return Vec::new();
        };
        let (xs, ys) = cell_bounds(segment);
        let mut near: Vec<usize> = (xs.start() - 1..=xs.end() + 1)
            .flat_map(|x| (ys.start() - 1..=ys.end() + 1).map(move |y| (x, y)))
            .filter_map(|key| self.cells.get(&key))
            .flatten()
            .copied()
            .filter(|&other| other != index)
            .collect();
        near.sort_unstable();
        near.dedup();
        near
    }
}

/// A square's segments indexed once for its cuts, its cross-sections and its turnouts: their
/// cells, the physical track each is part of (`physical_tracks`), and the pairs of physical tracks
/// meeting at a junction.
struct SquareTracks {
    cells: SegmentCells,
    physical: Vec<(usize, bool)>,
    junctions: Junctions,
}

impl SquareTracks {
    fn new(segments: &[Option<LineSegment>]) -> Self {
        let (physical, junctions) = physical_tracks(segments);
        Self {
            cells: SegmentCells::new(segments),
            physical,
            junctions,
        }
    }

    /// For each segment, the segments beside it within their line's gate, in index order.
    fn besides(&self, segments: &[Option<LineSegment>]) -> Vec<Vec<Beside>> {
        (0..segments.len())
            .map(|index| {
                let Some(segment) = segments[index].as_ref() else {
                    return Vec::new();
                };
                self.cells
                    .near(segments, index)
                    .into_iter()
                    .filter_map(|other| {
                        let beside = segments[other].as_ref()?;
                        let gate = line_gate(segment.tags, beside.tags)?;
                        abreast_either_way(segment.ends, beside.ends, gate)
                            .map(|(range, map)| Beside { other, range, map })
                    })
                    .collect()
            })
            .collect()
    }

    /// The segments of `index`'s line near it, each with the line's lateral gate, on another
    /// physical track that meets its own at a junction and turning off it more steeply than the
    /// line's heading gate: a turnout, a crossover or a connecting curve and the track it leaves.
    /// A track of the line crossing it with no junction between them is neither (Sol 4 of the
    /// review of 2026-12-05).
    fn steep(&self, segments: &[Option<LineSegment>], index: usize) -> Vec<(usize, f64)> {
        let Some(segment) = segments[index].as_ref() else {
            return Vec::new();
        };
        let own = self.physical[index].0;
        self.cells
            .near(segments, index)
            .into_iter()
            .filter_map(|other| {
                let beside = segments[other].as_ref()?;
                let (lateral, heading) = line_gate(segment.tags, beside.tags)?;
                let root = self.physical[other].0;
                (root != own
                    && self.junctions.contains(&(own.min(root), own.max(root)))
                    && crossing_angle_deg(segment.ends, beside.ends) >= heading)
                    .then_some((other, lateral))
            })
            .collect()
    }
}

/// The angle between two segments' lines, 0 to 90 degrees.
fn crossing_angle_deg(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> f64 {
    let (u, v) = (
        [a[1][0] - a[0][0], a[1][1] - a[0][1]],
        [b[1][0] - b[0][0], b[1][1] - b[0][1]],
    );
    let cross = u[0] * v[1] - u[1] * v[0];
    let dot = u[0] * v[0] + u[1] * v[1];
    cross.abs().atan2(dot.abs()).to_degrees()
}

/// The point at `fraction` of a segment.
fn point_at([a, b]: [[f64; 2]; 2], fraction: f64) -> [f64; 2] {
    [
        a[0] + fraction * (b[0] - a[0]),
        a[1] + fraction * (b[1] - a[1]),
    ]
}

/// The distance in metres from a point to a segment.
fn distance_to_segment_m(point: [f64; 2], [s, t]: [[f64; 2]; 2]) -> f64 {
    let (dx, dy) = (t[0] - s[0], t[1] - s[1]);
    let squared = dx * dx + dy * dy;
    let fraction = if squared > 0.0 {
        (((point[0] - s[0]) * dx + (point[1] - s[1]) * dy) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point[0] - s[0] - fraction * dx).hypot(point[1] - s[1] - fraction * dy)
}

/// The stretch of `segment` within `reach` metres of `other`, fractions of `segment`: the distance
/// from a point moving along a line to a segment is convex, so the stretch is one interval, its
/// nearest point found by thirds and its ends by halving.
fn stretch_within(segment: [[f64; 2]; 2], other: [[f64; 2]; 2], reach: f64) -> Option<[f64; 2]> {
    let distance = |fraction: f64| distance_to_segment_m(point_at(segment, fraction), other);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..80 {
        let (a, b) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
        if distance(a) <= distance(b) {
            high = b;
        } else {
            low = a;
        }
    }
    let nearest = 0.5 * (low + high);
    if distance(nearest) > reach {
        return None;
    }
    let edge = |mut inside: f64, mut outside: f64| {
        if distance(outside) <= reach {
            return outside;
        }
        for _ in 0..60 {
            let middle = 0.5 * (inside + outside);
            if distance(middle) <= reach {
                inside = middle;
            } else {
                outside = middle;
            }
        }
        inside
    };
    Some([edge(nearest, 0.0), edge(nearest, 1.0)])
}

/// Where `other` runs beside `track` by the feet of either on the other: the stretch of `track`
/// and the map to `other`'s fractions. Held to the track's own feet the relation was one-sided:
/// a short twin at an angle reached the main track by its feet while the main's never reached it,
/// so the twin took half the prior beside the main's whole (review of 2026-12-05).
pub(super) fn abreast_either_way(
    track: [[f64; 2]; 2],
    other: [[f64; 2]; 2],
    limits: (f64, f64),
) -> Option<([f64; 2], [f64; 2])> {
    if let Some(found) = beside_m(track, other, limits) {
        return Some(found);
    }
    let (range, map) = beside_m(other, track, limits)?;
    let ends = [foot_fraction(map, range[0]), foot_fraction(map, range[1])];
    let span = ends[1] - ends[0];
    if span.abs() < 1e-9 {
        return None;
    }
    let slope = (range[1] - range[0]) / span;
    Some((
        [ends[0].min(ends[1]), ends[0].max(ends[1])],
        [
            range[0] - ends[0] * slope,
            range[0] + (1.0 - ends[0]) * slope,
        ],
    ))
}

/// The tracks of `index`'s cross-section at `fraction` of it: itself and every track reached from
/// it through tracks abreast of each other, one segment a physical track (`physical_tracks`, each
/// way along the segment, so a hairpin's two arms count twice), each found at the point `fraction`
/// maps to, or within `slack_m` metres of where it runs beside; the segments of `index`'s line
/// (`one_line`), their physical tracks with their way along `index`, and the closure's segments.
/// Bounded by a distance from the point asked, the tracks of one section counted different sets,
/// an 80-train prior over four tracks 40 m apart 93.3 trains (Sol 1 of the review of 2026-12-05).
fn section_at(
    segments: &[Option<LineSegment>],
    besides: &[Vec<Beside>],
    physical: &[(usize, bool)],
    (index, fraction): (usize, f64),
    slack_m: f64,
) -> (Members, Vec<TrackKey>, Members) {
    let Some(own) = segments[index].as_ref() else {
        return (vec![(index, fraction)], Vec::new(), vec![(index, fraction)]);
    };
    let direction = |segment: &LineSegment| {
        let [a, b] = segment.ends;
        [b[0] - a[0], b[1] - a[1]]
    };
    let heading = direction(own);
    let track = |at: usize| {
        let along = direction(segments[at].as_ref().unwrap());
        let (root, flipped) = physical[at];
        (
            root,
            (along[0] * heading[0] + along[1] * heading[1] >= 0.0) != flipped,
        )
    };
    let mut members = vec![(index, fraction)];
    let mut seen = vec![track(index)];
    let mut queue = VecDeque::from([(index, fraction)]);
    while let Some((at, fraction)) = queue.pop_front() {
        let slack = slack_m / length(segments[at].as_ref().unwrap());
        for beside in &besides[at] {
            if fraction < beside.range[0] - slack || fraction > beside.range[1] + slack {
                continue;
            }
            let key = track(beside.other);
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let foot = foot_fraction(beside.map, fraction);
            members.push((beside.other, foot));
            queue.push_back((beside.other, foot));
        }
    }
    let closure = members.clone();
    let mut members = one_line(segments, besides, members);
    members[1..].sort_unstable_by_key(|member| member.0);
    let mut keys: Vec<TrackKey> = members.iter().map(|&(at, _)| track(at)).collect();
    keys.sort_unstable();
    (members, keys, closure)
}

/// A line's identity in a closure (`one_line`): a ref, or a name no ref of the closure carries.
/// Ordered, so that of two lines reaching a track in as many steps the lower takes it whatever
/// the order of the square's rows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LineKey<'a> {
    Ref(&'a str),
    Name(&'a str),
}

/// The tracks of a closure (its first the track asked) that count with that track's line: a
/// closure through tracks with neither ref nor name reaches two lines (Sol 2 of the sixth reading:
/// a line left at the zero another line's train gave its section, 56.6 km in India, a prior shared
/// over two lines' tracks, 673 km outside Europe). A track's line is its ref; a track with a name
/// and no ref is the line of the one ref of the closure whose tracks carry that name, or of the
/// name where none does, and of no line of its own where two refs carry it. Where the closure
/// holds two lines, a track of no line counts with the line that reaches it first through the
/// closure's tracks beside each other anywhere along their segments, the lower where two reach it
/// in one step (walked at each track's foot, as the closure is, the 2024 world's rows whose
/// sections' tracks count different sets came to 94.4 km against 94.0; Grok 2 and Sol 3 of the
/// final reading of round 7). Lines by the
/// lowest segment of the tracks related to each one split a line tagged three ways by the order
/// of its segments, one prior twice abreast, and joined two refs through the name they share
/// (the reading of round 7).
fn one_line<'a>(
    segments: &[Option<LineSegment<'a>>],
    besides: &[Vec<Beside>],
    members: Members,
) -> Members {
    let tags = |position: usize| segments[members[position].0].as_ref().unwrap().tags;
    let mut name_refs: HashMap<&str, Option<&str>> = HashMap::new();
    for position in 0..members.len() {
        let LineTags {
            corridor: reference,
            corridor_name: name,
            ..
        } = tags(position);
        if !reference.is_empty() && !name.is_empty() {
            name_refs
                .entry(name)
                .and_modify(|only| {
                    if *only != Some(reference) {
                        *only = None;
                    }
                })
                .or_insert(Some(reference));
        }
    }
    let mut line: Vec<Option<LineKey>> = (0..members.len())
        .map(|position| {
            let LineTags {
                corridor: reference,
                corridor_name: name,
                ..
            } = tags(position);
            if !reference.is_empty() {
                Some(LineKey::Ref(reference))
            } else if name.is_empty() {
                None
            } else {
                name_refs
                    .get(name)
                    .map_or(Some(LineKey::Name(name)), |only| only.map(LineKey::Ref))
            }
        })
        .collect();
    let mut lines = line.iter().flatten();
    let first = lines.next();
    if lines.all(|other| Some(other) == first) {
        return members;
    }
    let position: HashMap<usize, usize> = members
        .iter()
        .enumerate()
        .map(|(position, &(at, _))| (at, position))
        .collect();
    let mut frontier: Vec<usize> = (0..members.len())
        .filter(|&position| line[position].is_some())
        .collect();
    while !frontier.is_empty() {
        let mut reached: HashMap<usize, LineKey> = HashMap::new();
        for &from in &frontier {
            for beside in &besides[members[from].0] {
                if let Some(&to) = position.get(&beside.other)
                    && line[to].is_none()
                {
                    let label = line[from].unwrap();
                    reached
                        .entry(to)
                        .and_modify(|lowest| *lowest = (*lowest).min(label))
                        .or_insert(label);
                }
            }
        }
        for (&to, &label) in &reached {
            line[to] = Some(label);
        }
        frontier = reached.into_keys().collect();
    }
    let own = line[0];
    members
        .into_iter()
        .zip(&line)
        .filter(|(_, label)| **label == own)
        .map(|(member, _)| member)
        .collect()
}

/// The fractions of each segment where its cross-section changes, each cutting every track of the
/// section there at once: where the set of its line's physical tracks abreast changes (an end of a
/// stretch beside a segment whose two sides differ), so a twin's way split or a cut adds no row;
/// and where a claim on it ends (`claim_ends`, fractions of each segment, its ends included), so
/// every track of the section beside the train stops its prior where the train stops. And where
/// a turnout leaves its line's lateral gate beside the track it leaves (`SquareTracks::steep`).
pub(super) fn partition_cuts(
    segments: &[Option<LineSegment>],
    claim_ends: &[Vec<f64>],
) -> Vec<Vec<f64>> {
    let tracks = SquareTracks::new(segments);
    let besides = tracks.besides(segments);
    let physical = &tracks.physical;
    let tolerance: Vec<f64> = segments
        .iter()
        .map(|segment| {
            segment
                .as_ref()
                .map_or(1.0, |segment| CUT_TOLERANCE_M / length(segment).max(1e-9))
        })
        .collect();
    // Each segment's cuts kept sorted and joined within the tolerance as they come, found by binary
    // search: compared with every cut one by one they took time with the square of their number,
    // and gathered before the join, a station's sections cutting all their tracks at every point
    // held billions of copies (France's finalization at 48 GB; review of 2026-12-05).
    let mut cuts: Vec<Vec<f64>> = vec![Vec::new(); segments.len()];
    let near_cut = |list: &[f64], cut: f64, tolerance: f64| {
        let position = list.partition_point(|old| *old < cut);
        (position > 0 && cut - list[position - 1] < tolerance)
            || (position < list.len() && list[position] - cut < tolerance)
    };
    let add = |cuts: &mut Vec<Vec<f64>>, at: usize, cut: f64| {
        let tolerance = tolerance[at];
        if cut <= tolerance || cut >= 1.0 - tolerance || near_cut(&cuts[at], cut, tolerance) {
            return;
        }
        let position = cuts[at].partition_point(|old| *old < cut);
        cuts[at].insert(position, cut);
    };
    // Such a point cuts every track the section reaches, on either side of a change, at its own
    // fraction, at once: carried from track to track in rounds the cuts took a number of rounds
    // that depended on the order of the rows (Sol 7 of the review of 2026-12-05), and a claim's
    // ends carried one step beside it missed a fourth track, a third with a claim elsewhere and
    // the ends at a piece's (the prior beside the train; Sol 2, Grok 1 of the review of
    // 2026-12-05). A change of the set cuts every track of the closure, each line's: a track one
    // line leaves for another changes both lines' sets, and cut on the first line's tracks only,
    // which kept the point from being looked at again, the other line's rows counted the set at
    // their middles on both sides, 186.7 of 160 (the final reading of round 7).
    for (index, list) in besides.iter().enumerate() {
        let half = 0.5 * tolerance[index];
        let inside = |cut: &f64| *cut > tolerance[index] && *cut < 1.0 - tolerance[index];
        let mut candidates: Vec<(f64, bool)> = list
            .iter()
            .flat_map(|beside| beside.range)
            .filter(inside)
            .map(|cut| (cut, false))
            .chain(claim_ends[index].iter().map(|&end| (end, true)))
            .collect();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        candidates.dedup_by(|next, kept| {
            let one = next.0 - kept.0 < tolerance[index];
            kept.1 |= one && next.1;
            one
        });
        for (candidate, claim_end) in candidates {
            // A point some other track of the section already cut is a change of this one's too.
            if near_cut(&cuts[index], candidate, tolerance[index]) {
                continue;
            }
            if claim_end {
                let (members, _, _) =
                    section_at(segments, &besides, physical, (index, candidate), 0.0);
                for (member, fraction) in members {
                    add(&mut cuts, member, fraction);
                }
                continue;
            }
            let (_, keys_before, before) =
                section_at(segments, &besides, physical, (index, candidate - half), 0.0);
            let (_, keys_after, after) =
                section_at(segments, &besides, physical, (index, candidate + half), 0.0);
            if keys_before != keys_after {
                for (member, fraction) in before.into_iter().chain(after) {
                    add(&mut cuts, member, fraction);
                }
            }
        }
    }
    // A turnout's stretch beside the track it leaves ends where it leaves the line's lateral gate:
    // beyond, it is a track of its own and keeps its line's prior, where the whole of a 2 km
    // branch leaving a timetabled line at 25 degrees took none (Grok 2, Sol 4 of the review of
    // 2026-12-05).
    for index in 0..segments.len() {
        for (other, lateral) in tracks.steep(segments, index) {
            let ends = |at: usize| segments[at].as_ref().map(|segment| segment.ends);
            if let (Some(segment), Some(beside)) = (ends(index), ends(other))
                && let Some(stretch) = stretch_within(segment, beside, lateral)
            {
                for cut in stretch {
                    add(&mut cuts, index, cut);
                }
            }
        }
    }
    cuts
}

/// Physical tracks: pieces joined where they continue each other at an end no third piece meets,
/// each with its way along its track, so that a track's key at a point (its root, and whether it
/// runs along the reference there) does not depend on how OSM split or ordered its ways (the same
/// twin stored the other way round took a second slot; review of 2026-12-05), while a hairpin's
/// arms, running opposite ways along one track, count twice.
pub(super) struct OrientedTracks {
    parent: Vec<usize>,
    flipped: Vec<bool>,
}

impl OrientedTracks {
    pub(super) fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
            flipped: vec![false; count],
        }
    }

    /// The track's root and whether `index` runs against the root's way.
    pub(super) fn root(&mut self, index: usize) -> (usize, bool) {
        let mut path = Vec::new();
        let (mut at, mut against) = (index, false);
        while self.parent[at] != at {
            path.push(at);
            against ^= self.flipped[at];
            at = self.parent[at];
        }
        let mut to_root = against;
        for node in path {
            let own = self.flipped[node];
            self.parent[node] = at;
            self.flipped[node] = to_root;
            to_root ^= own;
        }
        (at, against)
    }

    /// Joins `a` and `b` into one track, `b` running against `a` where `against`.
    pub(super) fn join(&mut self, a: usize, b: usize, against: bool) {
        let ((root_a, flip_a), (root_b, flip_b)) = (self.root(a), self.root(b));
        if root_a != root_b {
            let (keep, attach) = (root_a.min(root_b), root_a.max(root_b));
            self.parent[attach] = keep;
            self.flipped[attach] = flip_a ^ flip_b ^ against;
        }
    }

    /// Every piece's root and whether it runs against the root's way.
    pub(super) fn all(mut self) -> Vec<(usize, bool)> {
        (0..self.parent.len())
            .map(|index| self.root(index))
            .collect()
    }
}

/// Which physical track each segment is part of, and its way along it (`OrientedTracks`):
/// segments meeting at an end no third segment meets continue one track (a way split, a cut),
/// segments at a switch are tracks of their own; and the pairs of tracks meeting at a switch.
fn physical_tracks(segments: &[Option<LineSegment>]) -> (Vec<(usize, bool)>, Junctions) {
    let mut ends: HashMap<[u64; 2], Vec<(usize, usize)>> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        if let Some(segment) = segment {
            for (end, point) in segment.ends.iter().enumerate() {
                ends.entry(point.map(f64::to_bits))
                    .or_default()
                    .push((index, end));
            }
        }
    }
    let mut tracks = OrientedTracks::new(segments.len());
    for meeting in ends.values() {
        if let [(a, end_a), (b, end_b)] = meeting[..]
            && a != b
        {
            tracks.join(a, b, end_a == end_b);
        }
    }
    let physical = tracks.all();
    let mut junctions = HashSet::new();
    for meeting in ends.values().filter(|meeting| meeting.len() > 2) {
        for (position, &(a, _)) in meeting.iter().enumerate() {
            for &(b, _) in &meeting[position + 1..] {
                let (a, b) = (physical[a].0, physical[b].0);
                if a != b {
                    junctions.insert((a.min(b), a.max(b)));
                }
            }
        }
    }
    (physical, junctions)
}

/// Each segment's cross-section at its middle (`section_at`), looking past the ends of where its
/// tracks run beside each other as far as the partition's probes stand from a change: where the
/// twin of a track bent at a vertex, the stretch whose feet fall on neither of its two segments,
/// 0.14 m by a 2.4 degree bend 4.9 m off, is no change the partition cuts, and a track whose middle
/// fell in it read its line's prior alone beside the twin's half (Sol 3 of the review of
/// 2026-12-05). And the turnouts: each segment
/// whose middle lies within the lateral gate of a steep neighbour (`SquareTracks::steep`), with
/// that neighbour.
pub(super) fn cross_sections(
    segments: &[Option<LineSegment>],
) -> (Vec<Vec<usize>>, Vec<(usize, usize)>) {
    let tracks = SquareTracks::new(segments);
    let besides = tracks.besides(segments);
    let sections = (0..segments.len())
        .map(|index| {
            section_at(
                segments,
                &besides,
                &tracks.physical,
                (index, 0.5),
                0.5 * CUT_TOLERANCE_M,
            )
            .0
            .into_iter()
            .map(|(member, _)| member)
            .collect()
        })
        .collect();
    drop(besides);
    let turnouts = (0..segments.len())
        .flat_map(|index| {
            let Some(segment) = segments[index].as_ref() else {
                return Vec::new();
            };
            let middle = point_at(segment.ends, 0.5);
            tracks
                .steep(segments, index)
                .into_iter()
                .filter(|&(other, lateral)| {
                    segments[other]
                        .as_ref()
                        .is_some_and(|beside| distance_to_segment_m(middle, beside.ends) <= lateral)
                })
                .map(|(other, _)| (index, other))
                .collect()
        })
        .collect();
    (sections, turnouts)
}
