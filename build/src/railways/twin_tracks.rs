//! The corridor partition of a line's tracks: along each track, the stretches where one set of its
//! line's parallel tracks runs abreast, over which a passage's trains are shared evenly.
use super::cross_sections::{OrientedTracks, abreast_either_way};
use super::network::{Edge, Network};
use super::parallel_geometry::{LineTags, foot_fraction, line_gate};
use crate::osm::geometry::wrapped_longitude_delta;
use std::collections::{HashMap, VecDeque};

/// Cells of 0.001 degrees of latitude by 0.001 degrees of longitude times the latitude's cosine,
/// about 110 m on a side anywhere: a point and its neighbouring cells hold every edge passing
/// within the widest twin gate (50 m) of it, in Narvik as in Nairobi (degree cells left a track 49 m
/// away two columns over at 68 degrees; review of 2026-12-04).
const CELL_DEGREES: f64 = 0.001;
/// Cuts of a passage closer together than this along its edge are one.
const CUT_TOLERANCE_M: f64 = 1e-4;

/// A passage's stretch on one twin track, as fractions of the twin's edge.
pub struct TwinStretch {
    pub edge: usize,
    pub from: f64,
    pub to: f64,
}

/// A piece of a passage, as fractions of its edge, where the same tracks run abreast of it: the
/// share of the passage's trains each of those tracks carries, whether the walked track is one of
/// them, and the piece's stretch on each twin.
pub struct SharedPiece {
    pub from: f64,
    pub to: f64,
    pub share: f64,
    pub walked: bool,
    pub twins: Vec<TwinStretch>,
}

/// A twin edge beside a track: the stretch of the track it runs abreast of, as fractions of the
/// track, and the map from a fraction of the track to the twin's fraction at its foot.
#[derive(Clone, Copy)]
struct Twin {
    edge: usize,
    abreast: [f64; 2],
    map: [f64; 2],
}

/// A piece of an edge's partition, as fractions of the edge: the other tracks of its line abreast
/// there, one edge a physical track, each with the map from the edge's fractions to its own.
struct PartitionPiece {
    from: f64,
    to: f64,
    tracks: Vec<(usize, [f64; 2])>,
}

pub struct TwinTracks<'a> {
    network: &'a Network,
    carries: fn(u8) -> bool,
    cells: EdgeCells,
    twins: HashMap<usize, Vec<Twin>>,
    partitions: HashMap<usize, Vec<PartitionPiece>>,
    /// Each edge's physical track and whether it runs against the track's way
    /// (`cross_sections::OrientedTracks`): edges continuing each other through nodes no third
    /// track meets are one track, a way split or bent beside a track one, a hairpin's arms two.
    tracks: Vec<(usize, bool)>,
}

/// Edges by the cells their points pass through, to find the edges near another.
pub(super) struct EdgeCells {
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl EdgeCells {
    pub(super) fn new(network: &Network, edges: impl Iterator<Item = usize>) -> Self {
        let mut cells = HashMap::<(i32, i32), Vec<usize>>::new();
        for index in edges {
            for point in samples(&network.edges[index]) {
                let bucket = cells.entry(cell(point)).or_default();
                if bucket.last() != Some(&index) {
                    bucket.push(index);
                }
            }
        }
        Self { cells }
    }

    /// The edges passing within the widest gate of a line's tracks of `track`, and some farther,
    /// each once in index order; near the antimeridian also those across it.
    pub(super) fn near(&self, track: &Edge) -> Vec<usize> {
        let mut near: Vec<usize> = samples(track)
            .flat_map(|point| {
                let across = (point[1].abs() > 180.0 - 2.0 * CELL_DEGREES)
                    .then(|| [point[0], point[1] - 360.0 * point[1].signum()]);
                std::iter::once(point).chain(across)
            })
            .flat_map(|point| {
                let (y, x) = cell(point);
                (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (y + dy, x + dx)))
            })
            .filter_map(|key| self.cells.get(&key))
            .flatten()
            .copied()
            .collect();
        near.sort_unstable();
        near.dedup();
        near
    }
}

fn cell(point: [f64; 2]) -> (i32, i32) {
    let cosine = point[0].to_radians().cos().max(0.05);
    (
        (point[0] / CELL_DEGREES).floor() as i32,
        (point[1] * cosine / CELL_DEGREES).floor() as i32,
    )
}

/// Points along an edge no farther apart than half a cell, its ends included.
fn samples(edge: &Edge) -> impl Iterator<Item = [f64; 2]> + '_ {
    let [a, b] = edge.points;
    let east = wrapped_longitude_delta(a[1], b[1]);
    let span = (b[0] - a[0])
        .abs()
        .max(east.abs() * a[0].to_radians().cos());
    let steps = (2.0 * span / CELL_DEGREES).ceil().max(1.0) as usize;
    (0..=steps).map(move |step| {
        let fraction = step as f64 / steps as f64;
        [a[0] + fraction * (b[0] - a[0]), a[1] + fraction * east]
    })
}

/// Metres east and north of `origin`, at the origin's latitude.
fn metres(origin: [f64; 2], point: [f64; 2]) -> [f64; 2] {
    let cosine = origin[0].to_radians().cos();
    [
        wrapped_longitude_delta(origin[1], point[1]) * 111_320.0 * cosine,
        (point[0] - origin[0]) * 110_540.0,
    ]
}

/// A track's line tags (`parallel_geometry::line_gate`).
fn tags(edge: &Edge) -> LineTags<'_> {
    LineTags {
        rail_type: edge.rail_type,
        usage: edge.usage,
        corridor: &edge.corridor,
        corridor_name: &edge.corridor_name,
    }
}

/// Where `other` runs beside `track` within `limits` (`cross_sections::abreast_either_way`, by the
/// feet of either on the other, in metres about `other`'s start): the stretch of `track` and the
/// map to `other`'s fractions. A track runs beside every other edge, of its own way too, that is
/// not itself.
pub(super) fn abreast_stretch(
    track: &Edge,
    other: &Edge,
    limits: (f64, f64),
) -> Option<([f64; 2], [f64; 2])> {
    if std::ptr::eq(track, other) || track.traversal_only || other.traversal_only {
        return None;
    }
    let origin = other.points[0];
    let plane = |point: [f64; 2]| metres(origin, point);
    abreast_either_way(track.points.map(plane), other.points.map(plane), limits)
}

impl<'a> TwinTracks<'a> {
    /// The partition index of a network's tracks for one kind of train, whose tracks `carries`
    /// tells by their traffic mode (`parallel_tracks::carries_passengers` or `carries_freight`): a
    /// track not mapped for that kind, or one a yard's polygon takes for its own
    /// (`Network::yard_edges`), is no other track's twin and takes no share of its passage.
    pub fn new(network: &'a Network, carries: fn(u8) -> bool) -> Self {
        let takes_shares = (0..network.edges.len()).filter(|&index| {
            let edge = &network.edges[index];
            !edge.traversal_only
                && carries(edge.traffic_mode)
                && !network.yard_edges.contains(&index)
        });
        let mut tracks = OrientedTracks::new(network.edges.len());
        for (node, edges) in network.adjacency.iter().enumerate() {
            if let [a, b] = edges[..]
                && a != b
            {
                let starts = |edge: usize| network.edges[edge].nodes[0] == node;
                tracks.join(a, b, starts(a) == starts(b));
            }
        }
        Self {
            network,
            carries,
            cells: EdgeCells::new(network, takes_shares),
            twins: HashMap::new(),
            partitions: HashMap::new(),
            tracks: tracks.all(),
        }
    }

    /// The twin edges abreast of `edge`, by the gates of one line's tracks (`line_gate`), each over
    /// the stretch of `edge` where it stays within them, a track meeting `edge` at a switch included
    /// up to where it parts, and an arm of a hairpin of its own way. Ordered by OSM piece, so that
    /// the partition does not depend on the order the network was read in.
    fn twins(&mut self, edge: usize) -> &[Twin] {
        let network = self.network;
        let cells = &self.cells;
        self.twins.entry(edge).or_insert_with(|| {
            let track = &network.edges[edge];
            let mut found: Vec<Twin> = cells
                .near(track)
                .into_iter()
                .filter_map(|other| {
                    let beside = &network.edges[other];
                    let limits = line_gate(tags(track), tags(beside))?;
                    let (abreast, map) = abreast_stretch(track, beside, limits)?;
                    Some(Twin {
                        edge: other,
                        abreast,
                        map,
                    })
                })
                .collect();
            found.sort_by_key(|twin| network.osm_key(twin.edge));
            found
        })
    }

    /// The other tracks of `edge`'s line abreast of it at `fraction`: those beside it, and those
    /// beside them in turn, as a cross-section reaches them (`cross_sections::section_at`), one edge
    /// a physical track, each with the map from `edge`'s fractions to its own; and where any twin of
    /// those tracks begins or ends abreast, as fractions of `edge`, where the set may change.
    fn closure(&mut self, edge: usize, fraction: f64) -> (Vec<(usize, [f64; 2])>, Vec<f64>) {
        let key = |tracks: &[(usize, bool)], at: usize, along: bool| {
            let (root, flipped) = tracks[at];
            (root, along != flipped)
        };
        let mut seen = vec![key(&self.tracks, edge, true)];
        let (mut members, mut cuts) = (Vec::new(), Vec::new());
        let mut queue = VecDeque::from([(edge, fraction, [0.0_f64, 1.0])]);
        while let Some((at, at_fraction, map)) = queue.pop_front() {
            let slope = map[1] - map[0];
            for index in 0..self.twins(at).len() {
                let twin = self.twins(at)[index];
                if slope.abs() > 1e-12 {
                    cuts.extend(twin.abreast.map(|end| (end - map[0]) / slope));
                }
                if at_fraction < twin.abreast[0] || at_fraction > twin.abreast[1] {
                    continue;
                }
                let step = twin.map[1] - twin.map[0];
                let composed = [twin.map[0] + map[0] * step, twin.map[0] + map[1] * step];
                let track = key(&self.tracks, twin.edge, composed[1] >= composed[0]);
                if seen.contains(&track) {
                    continue;
                }
                seen.push(track);
                members.push((twin.edge, composed));
                queue.push_back((twin.edge, foot_fraction(twin.map, at_fraction), composed));
            }
        }
        (members, cuts)
    }

    /// The partition of a whole edge, cached: cut wherever the set of its line's tracks abreast
    /// changes, those beside a track beside it included, carried until no cut is new, and pieces
    /// with the same tracks joined again. Each piece's tracks are explored once, and new cuts are
    /// sorted into the old ones rather than compared with each of them: in a station's web of
    /// tracks the comparisons grew with the square of the cuts and France's matching stalled.
    fn partition(&mut self, edge: usize) -> &[PartitionPiece] {
        if !self.partitions.contains_key(&edge) {
            let tolerance = CUT_TOLERANCE_M / self.network.edges[edge].length.max(1e-9);
            let mut cuts: Vec<f64> = vec![0.0, 1.0];
            let mut explored = std::collections::HashSet::new();
            loop {
                let mut candidates: Vec<f64> = Vec::new();
                for pair in cuts.windows(2) {
                    if explored.insert((pair[0].to_bits(), pair[1].to_bits())) {
                        let (_, found) = self.closure(edge, 0.5 * (pair[0] + pair[1]));
                        candidates.extend(
                            found
                                .into_iter()
                                .filter(|cut| *cut > tolerance && *cut < 1.0 - tolerance),
                        );
                    }
                }
                candidates.sort_by(f64::total_cmp);
                candidates.dedup_by(|next, kept| *next - *kept < tolerance);
                let new: Vec<f64> = candidates
                    .into_iter()
                    .filter(|cut| {
                        let at = cuts.partition_point(|old| old < cut);
                        (at == 0 || cut - cuts[at - 1] >= tolerance)
                            && (at == cuts.len() || cuts[at] - cut >= tolerance)
                    })
                    .collect();
                if new.is_empty() {
                    break;
                }
                cuts.extend(new);
                cuts.sort_by(f64::total_cmp);
            }
            let mut pieces: Vec<PartitionPiece> = Vec::new();
            for pair in cuts.windows(2) {
                let tracks = self.closure(edge, 0.5 * (pair[0] + pair[1])).0;
                match pieces.last_mut() {
                    Some(last)
                        if last.tracks.len() == tracks.len()
                            && last.tracks.iter().zip(&tracks).all(|(a, b)| {
                                a.0 == b.0
                                    && (a.1[0] - b.1[0]).abs() < 1e-9
                                    && (a.1[1] - b.1[1]).abs() < 1e-9
                            }) =>
                    {
                        last.to = pair[1];
                    }
                    _ => pieces.push(PartitionPiece {
                        from: pair[0],
                        to: pair[1],
                        tracks,
                    }),
                }
            }
            self.partitions.insert(edge, pieces);
        }
        &self.partitions[&edge]
    }

    /// The pieces of a passage over `from`..`to` of `edge`, cut where its line's twin tracks
    /// begin and end abreast of it, each with the share of its trains every track there carries:
    /// a timetable says which line a train takes, not which of its tracks, and the router walks
    /// both directions on the track nearest the stops (the Paris to Marseille line at Livron, all
    /// 81 patterns on one of its two tracks; France round 2026-12-03). A point counts its physical
    /// tracks abreast, those beside a track beside it too, as a cross-section does, so a third track
    /// beyond the walked one's gate takes its share and no prior beside it (a third of the train,
    /// where it took none or 80/3 over the walked train's whole; review of 2026-12-05); a hairpin's
    /// two arms count two, a twin beside part of the passage shares only that part, and the shares
    /// at every point sum to the passage. A twin mapped as several ways in a row counts once at any
    /// point. A walked track not mapped for the kind of train gives its passage to the line's tracks
    /// beside it, and keeps it only where it runs alone; a walked yard track is the yard's no
    /// longer, and keeps its share.
    pub fn share(&mut self, edge: usize, from: f64, to: f64) -> Vec<SharedPiece> {
        let walked_takes_share = (self.carries)(self.network.edges[edge].traffic_mode);
        let (low, high) = (from.min(to), from.max(to));
        let tolerance = CUT_TOLERANCE_M / self.network.edges[edge].length.max(1e-9);
        let partition = self.partition(edge);
        let middle = 0.5 * (low + high);
        let mut pieces: Vec<SharedPiece> = Vec::new();
        for piece in partition {
            let (a, b) = (piece.from.max(low), piece.to.min(high));
            // A sliver under the cut tolerance at the passage's end is no piece, unless it is the
            // whole passage.
            let whole = piece.from <= middle && middle <= piece.to;
            if b - a <= 0.0 || (b - a < tolerance && !whole) {
                continue;
            }
            let walked = walked_takes_share || piece.tracks.is_empty();
            let share = 1.0 / (piece.tracks.len() + usize::from(walked)) as f64;
            let twins: Vec<TwinStretch> = piece
                .tracks
                .iter()
                .map(|&(twin, map)| TwinStretch {
                    edge: twin,
                    from: foot_fraction(map, a),
                    to: foot_fraction(map, b),
                })
                .collect();
            // A piece sharing as the last one did continues it: the walked track is cut only where
            // the number of tracks changes, not where a twin's way or edge does.
            if let Some(last) = pieces.last_mut()
                && last.share == share
                && last.walked == walked
            {
                last.to = b;
                for next in twins {
                    match last.twins.iter_mut().find(|stretch| {
                        stretch.edge == next.edge && (stretch.to - next.from).abs() < 1e-9
                    }) {
                        Some(stretch) => stretch.to = next.to,
                        None => last.twins.push(next),
                    }
                }
                continue;
            }
            pieces.push(SharedPiece {
                from: a,
                to: b,
                share,
                walked,
                twins,
            });
        }
        if from > to {
            pieces.reverse();
            for piece in &mut pieces {
                std::mem::swap(&mut piece.from, &mut piece.to);
                for stretch in &mut piece.twins {
                    std::mem::swap(&mut stretch.from, &mut stretch.to);
                }
            }
        }
        pieces
    }
}

#[cfg(test)]
#[path = "twin_tracks_tests.rs"]
mod tests;
