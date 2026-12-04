//! Share a walked passage's trains among its line's parallel tracks where they run abreast of it.
use super::network::{Edge, Network};
use super::parallel_geometry::{MIN_OVERLAP_M, same_line_limits, usage_family};
use super::parallel_tracks::carries_passengers;
use super::yards::YardEdgeKey;
use crate::osm::geometry::wrapped_longitude_delta;
use std::collections::{HashMap, HashSet};

// Grid cells of 0.001 degrees, at least 70 m wide up to 50 degrees of latitude: an edge and its
// neighbouring cells hold every edge passing within the widest twin gate (50 m) of it.
const CELL_DEGREES: f64 = 0.001;

/// A passage's stretch on one twin track, as fractions of the twin's edge.
pub struct TwinStretch {
    pub edge: usize,
    pub from: f64,
    pub to: f64,
}

/// A piece of a passage, as fractions of its edge, where the same tracks run abreast of it: the
/// share of the passage's trains each of those tracks and the walked one carry, and the piece's
/// stretch on each twin.
pub struct SharedPiece {
    pub from: f64,
    pub to: f64,
    pub share: f64,
    pub twins: Vec<TwinStretch>,
}

/// A twin edge beside a track: where it runs abreast and where its own ends project onto the
/// track, as fractions of the track, which maps a point of the track to a fraction of the twin.
struct Twin {
    edge: usize,
    way: i64,
    abreast: [f64; 2],
    ends: [f64; 2],
}

pub struct TwinTracks<'a> {
    network: &'a Network,
    cells: HashMap<(i32, i32), Vec<usize>>,
    twins: HashMap<usize, Vec<Twin>>,
}

fn cell(point: [f64; 2]) -> (i32, i32) {
    (
        (point[0] / CELL_DEGREES).floor() as i32,
        (point[1] / CELL_DEGREES).floor() as i32,
    )
}

/// Points along an edge no farther apart than half a cell, its ends included.
fn samples(edge: &Edge) -> impl Iterator<Item = [f64; 2]> + '_ {
    let [a, b] = edge.points;
    let span = (b[0] - a[0])
        .abs()
        .max(wrapped_longitude_delta(a[1], b[1]).abs());
    let steps = (2.0 * span / CELL_DEGREES).ceil().max(1.0) as usize;
    (0..=steps).map(move |step| {
        let fraction = step as f64 / steps as f64;
        [
            a[0] + fraction * (b[0] - a[0]),
            a[1] + fraction * wrapped_longitude_delta(a[1], b[1]),
        ]
    })
}

/// Metres east and north of `origin`, at the origin's latitude.
fn metres(origin: [f64; 2], point: [f64; 2]) -> [f64; 2] {
    let cosine = (origin[0] * std::f64::consts::PI / 180.0).cos();
    [
        wrapped_longitude_delta(origin[1], point[1]) * 111_320.0 * cosine,
        (point[0] - origin[0]) * 110_540.0,
    ]
}

/// Where another way's edge runs beside `track` within `lateral_limit` metres along the whole
/// stretch and `heading_limit` degrees, for at least 30 m, as fractions of `track`, with where
/// `other`'s ends project onto it; the stretch is where the two straight edges stay that close.
pub(super) fn running_beside(
    track: &Edge,
    other: &Edge,
    (lateral_limit, heading_limit): (f64, f64),
) -> Option<([f64; 2], [f64; 2])> {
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
    (to - from >= MIN_OVERLAP_M)
        .then_some(([from / length, to / length], ends.map(|end| end / length)))
}

/// Where `other` runs abreast of `track` as the same line's twin that may carry a share of its
/// passengers, by the gates that build a cross-section's tracks (`parallel_geometry`): the same
/// kind and use, not meeting it (a turnout's track), the same line by its tokens (or neither with
/// one, nearer and straighter); and not mapped freight-only, where no passenger train runs.
fn abreast(track: &Edge, edge: usize, other: &Edge) -> Option<Twin> {
    if !carries_passengers(other.traffic_mode)
        || other.rail_type != track.rail_type
        || usage_family(other.usage) != usage_family(track.usage)
        || track.nodes.iter().any(|node| other.nodes.contains(node))
    {
        return None;
    }
    let limits = same_line_limits(
        (&track.corridor, &track.corridor_name),
        (&other.corridor, &other.corridor_name),
    )?;
    let (abreast, ends) = running_beside(track, other, limits)?;
    Some(Twin {
        edge,
        way: other.way,
        abreast,
        ends,
    })
}

/// The fraction of a twin's edge abreast of the track's `fraction`.
fn fraction_on(twin: &Twin, fraction: f64) -> f64 {
    ((fraction - twin.ends[0]) / (twin.ends[1] - twin.ends[0])).clamp(0.0, 1.0)
}

impl<'a> TwinTracks<'a> {
    /// The twin index of a network, without the tracks a yard's polygon takes for its own
    /// (`yards`): those carry no passage.
    pub fn new(network: &'a Network, yard_tracks: &HashSet<YardEdgeKey>) -> Self {
        let mut cells = HashMap::<(i32, i32), Vec<usize>>::new();
        for (index, edge) in network.edges.iter().enumerate() {
            if edge.traversal_only || yard_tracks.contains(&(edge.square, edge.way, edge.segment)) {
                continue;
            }
            for point in samples(edge) {
                let bucket = cells.entry(cell(point)).or_default();
                if bucket.last() != Some(&index) {
                    bucket.push(index);
                }
            }
        }
        Self {
            network,
            cells,
            twins: HashMap::new(),
        }
    }

    /// The twin edges abreast of `edge`, each with where it runs beside it.
    fn twins(&mut self, edge: usize) -> &[Twin] {
        let network = self.network;
        let cells = &self.cells;
        self.twins.entry(edge).or_insert_with(|| {
            let track = &network.edges[edge];
            let mut candidates: Vec<usize> = samples(track)
                .flat_map(|point| {
                    let (y, x) = cell(point);
                    (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (y + dy, x + dx)))
                })
                .filter_map(|key| cells.get(&key))
                .flatten()
                .copied()
                .collect();
            candidates.sort_unstable();
            candidates.dedup();
            candidates
                .into_iter()
                .filter_map(|other| abreast(track, other, &network.edges[other]))
                .collect()
        })
    }

    /// The pieces of a passage over `from`..`to` of `edge`, cut where its line's twin tracks
    /// begin and end abreast of it, each with the share of its trains every track there carries:
    /// a timetable says which line a train takes, not which of its tracks, and the router walks
    /// both directions on the track nearest the stops (the Paris to Marseille line at Livron, all
    /// 81 patterns on one of its two tracks; France round 2026-12-03). A point counts its
    /// physical tracks, so a twin split into several ways is one track, a twin beside part of the
    /// passage shares only that part, and the shares at every point sum to the passage.
    pub fn share(&mut self, edge: usize, from: f64, to: f64) -> Vec<SharedPiece> {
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
                for (stretch, twin) in last.twins.iter_mut().zip(&beside) {
                    stretch.to = fraction_on(twin, b);
                }
                continue;
            }
            pieces.push(SharedPiece {
                from: a,
                to: b,
                share: 1.0 / (beside.len() + 1) as f64,
                twins: beside
                    .iter()
                    .map(|twin| TwinStretch {
                        edge: twin.edge,
                        from: fraction_on(twin, a),
                        to: fraction_on(twin, b),
                    })
                    .collect(),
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
