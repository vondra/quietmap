//! A square's cross-sections: the running tracks of one line abreast at each point, by the corridor
//! partition's gates and correspondence (`parallel_geometry::beside_m`), closed over tracks abreast
//! of each other and cut wherever their set changes, so every track of a cross-section counts the
//! same set and a line's count shared over it sums to the line's count.
use super::parallel_geometry::{LineTags, beside_m, foot_fraction, line_gate};
use std::collections::{HashMap, VecDeque};

/// Cuts closer together than this along a track are one.
const CUT_TOLERANCE_M: f64 = 0.5;
/// A cross-section reaches tracks within twice the widest gate of its point: chained beside each
/// other either way, a station's bundles of tracks joined into sections of hundreds of tracks,
/// France's batch took 40 to 64 GB, and its densest squares stalled (review of 2026-12-05).
const SECTION_REACH_M: f64 = 100.0;

/// A physical track and whether it runs along a reference segment there (`OrientedTracks`).
type TrackKey = (usize, bool);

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

/// For each segment, the segments beside it within their line's gate, in index order.
fn besides(segments: &[Option<LineSegment>]) -> Vec<Vec<Beside>> {
    let cells = SegmentCells::new(segments);
    (0..segments.len())
        .map(|index| {
            let Some(segment) = segments[index].as_ref() else {
                return Vec::new();
            };
            cells
                .near(segments, index)
                .into_iter()
                .filter_map(|other| {
                    let beside = segments[other].as_ref()?;
                    let gate = line_gate(segment.tags, beside.tags)?;
                    abreast_either_way(segment.ends, beside.ends, gate).map(|(range, map)| Beside {
                        other,
                        range,
                        map,
                    })
                })
                .collect()
        })
        .collect()
}

/// The steep same-line neighbours of a square's segments, asked one segment at a time and never
/// listed: listed for every row of Paris's 259:176 (508,721 rows), the pairs at its junctions
/// took France's finalization past 47 GB (review of 2026-12-05).
pub(super) struct SteepPairs<'s, 'a> {
    segments: &'s [Option<LineSegment<'a>>],
    physical: Vec<(usize, bool)>,
    cells: SegmentCells,
}

impl<'s, 'a> SteepPairs<'s, 'a> {
    pub(super) fn new(segments: &'s [Option<LineSegment<'a>>]) -> Self {
        Self {
            segments,
            physical: physical_tracks(segments),
            cells: SegmentCells::new(segments),
        }
    }

    /// Whether a segment of `index`'s line on another physical track, coming within the line's
    /// lateral gate of it while turning off it more steeply than its heading gate (`index` a
    /// turnout, a crossover or a connecting curve beside it, not one of its running tracks), is
    /// one `accept` takes.
    pub(super) fn any(&self, index: usize, accept: impl Fn(usize) -> bool) -> bool {
        let Some(segment) = self.segments[index].as_ref() else {
            return false;
        };
        self.cells
            .near(self.segments, index)
            .into_iter()
            .any(|other| {
                let Some(beside) = self.segments[other].as_ref() else {
                    return false;
                };
                let Some((lateral, heading)) = line_gate(segment.tags, beside.tags) else {
                    return false;
                };
                self.physical[other].0 != self.physical[index].0
                    && crossing_angle_deg(segment.ends, beside.ends) >= heading
                    && segment_distance_m(segment.ends, beside.ends) <= lateral
                    && accept(other)
            })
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

/// The least distance between two segments in metres: none where they cross, else the nearest of
/// their ends to the other.
fn segment_distance_m(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> f64 {
    let side = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let crosses = side(a[0], a[1], b[0]) * side(a[0], a[1], b[1]) < 0.0
        && side(b[0], b[1], a[0]) * side(b[0], b[1], a[1]) < 0.0;
    if crosses {
        return 0.0;
    }
    let to_segment = |p: [f64; 2], [s, t]: [[f64; 2]; 2]| {
        let (dx, dy) = (t[0] - s[0], t[1] - s[1]);
        let squared = dx * dx + dy * dy;
        let fraction = if squared > 0.0 {
            (((p[0] - s[0]) * dx + (p[1] - s[1]) * dy) / squared).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p[0] - s[0] - fraction * dx).hypot(p[1] - s[1] - fraction * dy)
    };
    [
        to_segment(a[0], b),
        to_segment(a[1], b),
        to_segment(b[0], a),
        to_segment(b[1], a),
    ]
    .into_iter()
    .fold(f64::INFINITY, f64::min)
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
/// maps to; the segments, and the physical tracks with their way along `index`.
fn section_at(
    segments: &[Option<LineSegment>],
    besides: &[Vec<Beside>],
    physical: &[(usize, bool)],
    index: usize,
    fraction: f64,
) -> (Vec<(usize, f64)>, Vec<TrackKey>) {
    let Some(own) = segments[index].as_ref() else {
        return (vec![(index, fraction)], Vec::new());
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
    let point_at = |at: usize, fraction: f64| {
        let [a, b] = segments[at].as_ref().unwrap().ends;
        [
            a[0] + fraction * (b[0] - a[0]),
            a[1] + fraction * (b[1] - a[1]),
        ]
    };
    let origin = point_at(index, fraction);
    let mut members = vec![(index, fraction)];
    let mut seen = vec![track(index)];
    let mut queue = VecDeque::from([(index, fraction)]);
    while let Some((at, fraction)) = queue.pop_front() {
        for beside in &besides[at] {
            if fraction < beside.range[0] || fraction > beside.range[1] {
                continue;
            }
            let key = track(beside.other);
            if seen.contains(&key) {
                continue;
            }
            let foot = foot_fraction(beside.map, fraction);
            let point = point_at(beside.other, foot);
            if (point[0] - origin[0]).hypot(point[1] - origin[1]) > SECTION_REACH_M {
                continue;
            }
            seen.push(key);
            members.push((beside.other, foot));
            queue.push_back((beside.other, foot));
        }
    }
    members[1..].sort_unstable_by_key(|member| member.0);
    seen.sort_unstable();
    (members, seen)
}

/// The fractions of each segment where the set of its line's physical tracks abreast changes,
/// where a track beside it, or beside a track beside it, begins or ends (an end of a stretch beside
/// a segment whose two sides differ, cutting the whole section there), so a twin's way split or a
/// cut adds no row; and where a claim beside it begins or ends.
pub(super) fn partition_cuts(
    segments: &[Option<LineSegment>],
    claim_ends: &[Vec<f64>],
    unclaimed: &[bool],
) -> Vec<Vec<f64>> {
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
    // Where the set of a segment's tracks abreast changes: at an end of a stretch beside it whose
    // two sides reach different physical tracks. Such a point cuts every track the section reaches
    // on either side, at its own fraction, at once: carried from track to track in rounds the cuts
    // took a number of rounds that depended on the order of the rows (Sol 7 of the review of
    // 2026-12-05), and carried until none was new they flooded a station's web of tracks.
    for (index, list) in besides.iter().enumerate() {
        let half = 0.5 * tolerance[index];
        let mut candidates: Vec<f64> = list
            .iter()
            .flat_map(|beside| beside.range)
            .filter(|&cut| cut > tolerance[index] && cut < 1.0 - tolerance[index])
            .collect();
        candidates.sort_by(f64::total_cmp);
        candidates.dedup_by(|next, kept| *next - *kept < tolerance[index]);
        for candidate in candidates {
            // A point some other track of the section already cut is a change of this one's too.
            if near_cut(&cuts[index], candidate, tolerance[index]) {
                continue;
            }
            let (before, keys_before) =
                section_at(segments, &besides, &physical, index, candidate - half);
            let (after, keys_after) =
                section_at(segments, &besides, &physical, index, candidate + half);
            if keys_before != keys_after {
                for (member, fraction) in before.into_iter().chain(after) {
                    add(&mut cuts, member, fraction);
                }
            }
        }
    }
    // A claim's ends, carried to the tracks beside its row that no claim reaches: such a track of
    // the section is cut where the train beside it begins and ends, so that its prior stops there;
    // uncut, a third track beyond the walked one's gate took the prior over its whole kilometre,
    // beside the train's halves too, 146.7 of 120 trains (Sol 1 of the review of 2026-12-05). One
    // step suffices: the walked track's twins carry the claim themselves. A claimed track is cut
    // by its own claims: carried to every track beside, the ends multiplied the rows of Paris's
    // 259:176 (483,269 already) until its finalization took 47 GB.
    for (index, list) in besides.iter().enumerate() {
        for beside in list.iter().filter(|beside| unclaimed[beside.other]) {
            for &end in &claim_ends[index] {
                if beside.range[0] < end && end < beside.range[1] {
                    add(&mut cuts, beside.other, foot_fraction(beside.map, end));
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
/// segments at a switch are tracks of their own.
fn physical_tracks(segments: &[Option<LineSegment>]) -> Vec<(usize, bool)> {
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
    tracks.all()
}

/// Each segment's cross-section at its middle (`section_at`).
pub(super) fn cross_sections(segments: &[Option<LineSegment>]) -> Vec<Vec<usize>> {
    let besides = besides(segments);
    let physical = physical_tracks(segments);
    (0..segments.len())
        .map(|index| {
            section_at(segments, &besides, &physical, index, 0.5)
                .0
                .into_iter()
                .map(|(member, _)| member)
                .collect()
        })
        .collect()
}
