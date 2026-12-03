//! Share a walked passage's trains among its line's parallel tracks, which carry the line's trains.
use super::network::{Edge, Network, project};
use super::parallel_geometry::{MIN_OVERLAP_FRACTION, same_line_limits, usage_family};
use crate::osm::geometry::wrapped_longitude_delta;
use std::collections::HashMap;

// Grid cells of 0.001 degrees, at least 70 m wide up to 50 degrees of latitude: an edge and its
// neighbouring cells hold every edge passing within the widest twin gate (50 m) of it.
const CELL_DEGREES: f64 = 0.001;

/// A passage's stretch on one twin track, as fractions of the twin's edge.
pub struct TwinStretch {
    pub edge: usize,
    pub from: f64,
    pub to: f64,
}

pub struct TwinTracks<'a> {
    network: &'a Network,
    cells: HashMap<(i32, i32), Vec<usize>>,
    twins: HashMap<usize, Vec<usize>>,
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
    (0..=steps).map(move |step| point_at(edge, step as f64 / steps as f64))
}

fn point_at(edge: &Edge, fraction: f64) -> [f64; 2] {
    let [a, b] = edge.points;
    [
        a[0] + fraction * (b[0] - a[0]),
        a[1] + fraction * wrapped_longitude_delta(a[1], b[1]),
    ]
}

/// Metres east and north of `origin`, at the origin's latitude.
fn metres(origin: [f64; 2], point: [f64; 2]) -> [f64; 2] {
    let cosine = (origin[0] * std::f64::consts::PI / 180.0).cos();
    [
        wrapped_longitude_delta(origin[1], point[1]) * 111_320.0 * cosine,
        (point[0] - origin[0]) * 110_540.0,
    ]
}

/// How far along `track` a parallel `other` edge runs abreast of it, in metres, when it is the
/// same line's twin by the gates that build a cross-section's tracks (`parallel_geometry`): the
/// same kind and use, not meeting it, the same ref or name (or neither, nearer and straighter).
fn abreast_m(track: &Edge, other: &Edge) -> Option<f64> {
    if other.way == track.way
        || track.traversal_only
        || other.traversal_only
        || other.rail_type != track.rail_type
        || usage_family(other.usage) != usage_family(track.usage)
        || track.nodes.iter().any(|node| other.nodes.contains(node))
    {
        return None;
    }
    let (lateral_limit, heading_limit) = same_line_limits(&track.corridor, &other.corridor)?;
    let origin = track.points[0];
    let end = metres(origin, track.points[1]);
    let length = end[0].hypot(end[1]);
    let (start_other, end_other) = (
        metres(origin, other.points[0]),
        metres(origin, other.points[1]),
    );
    let along = [end_other[0] - start_other[0], end_other[1] - start_other[1]];
    let other_length = along[0].hypot(along[1]);
    if length < 1e-6 || other_length < 1e-6 {
        return None;
    }
    let direction = [end[0] / length, end[1] / length];
    let cross = direction[0] * along[1] - direction[1] * along[0];
    let dot = direction[0] * along[0] + direction[1] * along[1];
    if cross.abs().atan2(dot.abs()).to_degrees() >= heading_limit {
        return None;
    }
    let position = |p: [f64; 2]| p[0] * direction[0] + p[1] * direction[1];
    let (first, second) = (position(start_other), position(end_other));
    let from = first.min(second).max(0.0);
    let to = first.max(second).min(length);
    if to <= from {
        return None;
    }
    let beside = point_at(track, (from + to) / 2.0 / length);
    (project(beside, other.points[0], other.points[1]).0 < lateral_limit).then_some(to - from)
}

impl<'a> TwinTracks<'a> {
    pub fn new(network: &'a Network) -> Self {
        let mut cells = HashMap::<(i32, i32), Vec<usize>>::new();
        for (index, edge) in network.edges.iter().enumerate() {
            if edge.traversal_only {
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

    /// The edges of the twin tracks running abreast of `edge` over at least the share of its
    /// length a cross-section's sibling must cover.
    fn twins(&mut self, edge: usize) -> &[usize] {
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
            let mut by_way = HashMap::<i64, (f64, Vec<usize>)>::new();
            for other in candidates {
                if let Some(abreast) = abreast_m(track, &network.edges[other]) {
                    let way = by_way.entry(network.edges[other].way).or_default();
                    way.0 += abreast;
                    way.1.push(other);
                }
            }
            let mut twins: Vec<usize> = by_way
                .into_values()
                .filter(|(abreast, _)| *abreast >= MIN_OVERLAP_FRACTION * track.length)
                .flat_map(|(_, edges)| edges)
                .collect();
            twins.sort_unstable();
            twins
        })
    }

    /// The share of a passage's trains each of its line's tracks carries over `from`..`to` of
    /// `edge`, and the passage's abreast stretch on each twin track: a timetable says which line a
    /// train takes, not which of its tracks, and the router walks both directions on the track
    /// nearest the stops (the Paris to Marseille line at Livron, all 81 patterns on one of its two
    /// tracks; France round 2026-12-03).
    pub fn share(&mut self, edge: usize, from: f64, to: f64) -> (f64, Vec<TwinStretch>) {
        let network = self.network;
        let track = &network.edges[edge];
        let (start, end) = (point_at(track, from), point_at(track, to));
        let stretches: Vec<TwinStretch> = self
            .twins(edge)
            .iter()
            .map(|&twin| {
                let other = &network.edges[twin];
                TwinStretch {
                    edge: twin,
                    from: project(start, other.points[0], other.points[1]).1,
                    to: project(end, other.points[0], other.points[1]).1,
                }
            })
            .filter(|stretch| stretch.from != stretch.to)
            .collect();
        let mut ways: Vec<i64> = stretches
            .iter()
            .map(|stretch| network.edges[stretch.edge].way)
            .collect();
        ways.sort_unstable();
        ways.dedup();
        (1.0 / (ways.len() + 1) as f64, stretches)
    }
}
