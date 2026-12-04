//! The corridor partition of a line's tracks: along each track, the stretches where one set of its
//! line's parallel tracks runs abreast, over which a passage's trains are shared evenly.
use super::network::{Edge, Network};
use super::parallel_geometry::{same_line_limits, usage_family};
use super::parallel_tracks::carries_passengers;
use crate::osm::geometry::wrapped_longitude_delta;
use std::collections::HashMap;

/// Cells of 0.001 degrees of latitude by 0.001 degrees of longitude times the latitude's cosine,
/// about 110 m on a side anywhere: a point and its neighbouring cells hold every edge passing
/// within the widest twin gate (50 m) of it, in Narvik as in Nairobi (degree cells left a track 49 m
/// away two columns over at 68 degrees; review of 2026-12-04).
const CELL_DEGREES: f64 = 0.001;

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
/// track.
#[derive(Clone, Copy)]
struct Twin {
    edge: usize,
    way: i64,
    abreast: [f64; 2],
}

pub struct TwinTracks<'a> {
    network: &'a Network,
    cells: EdgeCells,
    twins: HashMap<usize, Vec<Twin>>,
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
    /// each once in index order.
    pub(super) fn near(&self, track: &Edge) -> Vec<usize> {
        let mut near: Vec<usize> = samples(track)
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

/// The point at `fraction` along an edge.
fn point_at(edge: &Edge, fraction: f64) -> [f64; 2] {
    let [a, b] = edge.points;
    [
        a[0] + fraction * (b[0] - a[0]),
        a[1] + fraction * wrapped_longitude_delta(a[1], b[1]),
    ]
}

/// The fraction of `edge` nearest `point`: one point of a track maps to one point of its twin,
/// whichever edge of the track it was reached from, so a bend stamps no twin twice.
fn fraction_at(edge: &Edge, point: [f64; 2]) -> f64 {
    let end = metres(edge.points[0], edge.points[1]);
    let at = metres(edge.points[0], point);
    let length = end[0] * end[0] + end[1] * end[1];
    if length < 1e-12 {
        return 0.0;
    }
    ((at[0] * end[0] + at[1] * end[1]) / length).clamp(0.0, 1.0)
}

/// Where another way's edge runs beside `track` within `lateral_limit` metres along the whole
/// stretch and `heading_limit` degrees, as fractions of `track`; the stretch is where the two
/// straight edges stay that close, so two tracks meeting at a switch run abreast up to where they
/// part.
pub(super) fn abreast_stretch(
    track: &Edge,
    other: &Edge,
    (lateral_limit, heading_limit): (f64, f64),
) -> Option<[f64; 2]> {
    if other.way == track.way || track.traversal_only || other.traversal_only {
        return None;
    }
    let origin = track.points[0];
    let end = metres(origin, track.points[1]);
    let length = end[0].hypot(end[1]);
    let (start_other, end_other) = (
        metres(origin, other.points[0]),
        metres(origin, other.points[1]),
    );
    let along = [end_other[0] - start_other[0], end_other[1] - start_other[1]];
    if length < 1e-6 || along[0].hypot(along[1]) < 1e-6 {
        return None;
    }
    let direction = [end[0] / length, end[1] / length];
    let cross = direction[0] * along[1] - direction[1] * along[0];
    let dot = direction[0] * along[0] + direction[1] * along[1];
    if cross.abs().atan2(dot.abs()).to_degrees() >= heading_limit {
        return None;
    }
    let position = |p: [f64; 2]| p[0] * direction[0] + p[1] * direction[1];
    let lateral = |p: [f64; 2]| p[1] * direction[0] - p[0] * direction[1];
    let ends = [position(start_other), position(end_other)];
    let offsets = [lateral(start_other), lateral(end_other)];
    let mut from = ends[0].min(ends[1]).max(0.0);
    let mut to = ends[0].max(ends[1]).min(length);
    // The lateral offset varies linearly between the other edge's ends; keep where it is small.
    let slope = (offsets[1] - offsets[0]) / (ends[1] - ends[0]);
    if slope.abs() > 1e-12 {
        let bounds = [
            ends[0] + (-lateral_limit - offsets[0]) / slope,
            ends[0] + (lateral_limit - offsets[0]) / slope,
        ];
        from = from.max(bounds[0].min(bounds[1]));
        to = to.min(bounds[0].max(bounds[1]));
    } else if offsets[0].abs() >= lateral_limit {
        return None;
    }
    (to > from).then_some([from / length, to / length])
}

impl<'a> TwinTracks<'a> {
    /// The partition index of a network's tracks: a track mapped freight-only, or one a yard's
    /// polygon takes for its own (`Network::yard_edges`), is no other track's twin and takes no
    /// share of its passage.
    pub fn new(network: &'a Network) -> Self {
        let takes_shares = (0..network.edges.len()).filter(|&index| {
            let edge = &network.edges[index];
            !edge.traversal_only
                && carries_passengers(edge.traffic_mode)
                && !network.yard_edges.contains(&index)
        });
        Self {
            network,
            cells: EdgeCells::new(network, takes_shares),
            twins: HashMap::new(),
        }
    }

    /// The twin edges abreast of `edge`, by the gates of one line's tracks: the same kind and use,
    /// the same line by its tokens (or, where either has none, a nearer and straighter gate), each
    /// over the stretch of `edge` where it stays within the lateral and heading limits, a track
    /// meeting `edge` at a switch included up to where it parts. Ordered by OSM piece, so that the
    /// partition does not depend on the order the network was read in.
    fn twins(&mut self, edge: usize) -> &[Twin] {
        let network = self.network;
        let cells = &self.cells;
        self.twins.entry(edge).or_insert_with(|| {
            let track = &network.edges[edge];
            let mut twins: Vec<Twin> = cells
                .near(track)
                .into_iter()
                .filter_map(|other| {
                    let beside = &network.edges[other];
                    if beside.rail_type != track.rail_type
                        || usage_family(beside.usage) != usage_family(track.usage)
                    {
                        return None;
                    }
                    let limits = same_line_limits(
                        (&track.corridor, &track.corridor_name),
                        (&beside.corridor, &beside.corridor_name),
                    )?;
                    let abreast = abreast_stretch(track, beside, limits)?;
                    Some(Twin {
                        edge: other,
                        way: beside.way,
                        abreast,
                    })
                })
                .collect();
            let key = |twin: &Twin| {
                let beside = &network.edges[twin.edge];
                (beside.way, beside.segment, beside.extent[0].to_bits())
            };
            twins.sort_by_key(key);
            twins
        })
    }

    /// The pieces of a passage over `from`..`to` of `edge`, cut where its line's twin tracks
    /// begin and end abreast of it, each with the share of its trains every track there carries:
    /// a timetable says which line a train takes, not which of its tracks, and the router walks
    /// both directions on the track nearest the stops (the Paris to Marseille line at Livron, all
    /// 81 patterns on one of its two tracks; France round 2026-12-03). A point counts its
    /// physical tracks, so a twin split into several ways is one track, a twin beside part of the
    /// passage shares only that part, and the shares at every point sum to the passage. A walked
    /// track mapped freight-only gives its passage to the line's tracks beside it, and keeps it
    /// only where it runs alone; a walked yard track is the yard's no longer, and keeps its share.
    pub fn share(&mut self, edge: usize, from: f64, to: f64) -> Vec<SharedPiece> {
        let network = self.network;
        let track = &network.edges[edge];
        let walked_takes_share = carries_passengers(track.traffic_mode);
        let twins = self.twins(edge);
        let (low, high) = (from.min(to), from.max(to));
        let mut cuts = vec![low, high];
        for twin in twins {
            cuts.extend(
                twin.abreast
                    .into_iter()
                    .filter(|&cut| cut > low && cut < high),
            );
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        let stretch = |twin: &Twin, a: f64, b: f64| {
            let beside = &network.edges[twin.edge];
            TwinStretch {
                edge: twin.edge,
                from: fraction_at(beside, point_at(track, a)),
                to: fraction_at(beside, point_at(track, b)),
            }
        };
        let mut pieces: Vec<SharedPiece> = Vec::new();
        let mut previous: Option<Vec<usize>> = None;
        for pair in cuts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let middle = 0.5 * (a + b);
            // One twin edge a way at a point: a way is one physical track.
            let mut beside: Vec<&Twin> = Vec::new();
            for twin in twins {
                if twin.abreast[0] <= middle
                    && middle <= twin.abreast[1]
                    && beside.iter().all(|other| other.way != twin.way)
                {
                    beside.push(twin);
                }
            }
            let edges: Vec<usize> = beside.iter().map(|twin| twin.edge).collect();
            if previous.as_ref() == Some(&edges)
                && let Some(last) = pieces.last_mut()
            {
                last.to = b;
                for (piece, twin) in last.twins.iter_mut().zip(&beside) {
                    piece.to = stretch(twin, a, b).to;
                }
                continue;
            }
            let walked = walked_takes_share || beside.is_empty();
            pieces.push(SharedPiece {
                from: a,
                to: b,
                share: 1.0 / (beside.len() + usize::from(walked)) as f64,
                walked,
                twins: beside.iter().map(|twin| stretch(twin, a, b)).collect(),
            });
            previous = Some(edges);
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
