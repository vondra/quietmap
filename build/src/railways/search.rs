//! Deterministic shortest paths and rejection of distinct similarly short railway itineraries.
use super::network::{Edge, Network};
use super::parallel_geometry::RUNNING_TOGETHER;
use super::twin_tracks::{EdgeCells, abreast_stretch};
use std::collections::{HashMap, HashSet};

pub struct Path {
    pub length: f64,
    pub edges: Vec<usize>,
}
pub struct Search {
    distances: Vec<f64>,
    predecessors: Vec<(usize, usize)>,
    visited: Vec<bool>,
    touched: Vec<usize>,
}

// Equal distances pop in insertion order; of equally short ways to a node, `Search::relax` keeps one.
#[derive(Default)]
struct Queue(Vec<(f64, usize)>);
impl Queue {
    fn push(&mut self, distance: f64, node: usize) {
        self.0.push((distance, node));
        let mut index = self.0.len() - 1;
        while index > 0 {
            let parent = (index - 1) / 2;
            if self.0[parent].0 <= self.0[index].0 {
                break;
            }
            self.0.swap(parent, index);
            index = parent;
        }
    }
    fn pop(&mut self) -> Option<(f64, usize)> {
        let first = *self.0.first()?;
        let last = self.0.pop().unwrap();
        if !self.0.is_empty() {
            self.0[0] = last;
            let mut index = 0;
            loop {
                let mut smallest = index;
                for child in [index * 2 + 1, index * 2 + 2] {
                    if child < self.0.len() && self.0[child].0 < self.0[smallest].0 {
                        smallest = child;
                    }
                }
                if smallest == index {
                    break;
                }
                self.0.swap(index, smallest);
                index = smallest;
            }
        }
        Some(first)
    }
}

impl Search {
    /// Reaches `other` from `node` over `edge` at `distance` if no shorter way reached it, and of
    /// equally short ways keeps the one over the edge first in OSM order, so that equal routes are
    /// taken whatever the order the network was read in (review of 2026-12-04).
    fn relax(
        &mut self,
        network: &Network,
        node: usize,
        other: usize,
        edge: usize,
        distance: f64,
        queue: &mut Queue,
    ) {
        let known = self.distances[other];
        let earlier = self.predecessors[other].0;
        if distance < known {
            if known.is_infinite() {
                self.touched.push(other);
            }
            self.distances[other] = distance;
            self.predecessors[other] = (edge, node);
            queue.push(distance, other);
        } else if distance == known
            && earlier != usize::MAX
            && network.osm_key(edge) < network.osm_key(earlier)
        {
            self.predecessors[other] = (edge, node);
        }
    }

    pub fn new(nodes: usize) -> Self {
        Self {
            distances: vec![f64::INFINITY; nodes],
            predecessors: vec![(usize::MAX, usize::MAX); nodes],
            visited: vec![false; nodes],
            touched: Vec::new(),
        }
    }
    pub fn shortest(
        &mut self,
        network: &Network,
        from: usize,
        to: usize,
        allowed: &impl Fn(&Edge) -> bool,
        penalized: &HashSet<usize>,
    ) -> Option<Path> {
        self.penalized(network, from, to, allowed, penalized, 3.0)
    }
    pub fn penalized(
        &mut self,
        network: &Network,
        from: usize,
        to: usize,
        allowed: &impl Fn(&Edge) -> bool,
        penalized: &HashSet<usize>,
        penalty: f64,
    ) -> Option<Path> {
        for node in self.touched.drain(..) {
            self.distances[node] = f64::INFINITY;
            self.visited[node] = false;
        }
        let mut queue = Queue::default();
        self.distances[from] = 0.0;
        self.touched.push(from);
        queue.push(0.0, from);
        while let Some((distance, node)) = queue.pop() {
            if self.visited[node] {
                continue;
            }
            self.visited[node] = true;
            if node == to {
                break;
            }
            for &index in &network.adjacency[node] {
                let edge = &network.edges[index];
                if !allowed(edge) {
                    continue;
                }
                let other = if edge.nodes[0] == node {
                    edge.nodes[1]
                } else {
                    edge.nodes[0]
                };
                if self.visited[other] {
                    continue;
                }
                let next = distance
                    + edge.length
                        * if penalized.contains(&index) {
                            penalty
                        } else {
                            1.0
                        };
                self.relax(network, node, other, index, next, &mut queue);
            }
        }
        if self.distances[to].is_infinite() {
            return None;
        }
        let mut path = Path {
            length: 0.0,
            edges: Vec::new(),
        };
        let mut node = to;
        while node != from {
            let (edge, previous) = self.predecessors[node];
            path.edges.push(edge);
            path.length += network.edges[edge].length;
            node = previous;
        }
        path.edges.reverse();
        Some(path)
    }

    /// The shortest path from any of `sources` to any of `targets`, each node with the length it
    /// adds to a path from or to it: the indices of the source and target taken, and the path.
    pub fn shortest_among(
        &mut self,
        network: &Network,
        sources: &[(usize, f64)],
        targets: &[(usize, f64)],
        allowed: &impl Fn(&Edge) -> bool,
    ) -> Option<(usize, usize, Path)> {
        for node in self.touched.drain(..) {
            self.distances[node] = f64::INFINITY;
            self.visited[node] = false;
        }
        let mut queue = Queue::default();
        let mut origin = HashMap::new();
        for (index, &(node, length)) in sources.iter().enumerate() {
            if length < self.distances[node] {
                if self.distances[node].is_infinite() {
                    self.touched.push(node);
                }
                self.distances[node] = length;
                self.predecessors[node] = (usize::MAX, usize::MAX);
                origin.insert(node, index);
                queue.push(length, node);
            }
        }
        let mut best: Option<(usize, f64)> = None;
        while let Some((distance, node)) = queue.pop() {
            if best.is_some_and(|(_, length)| distance >= length) {
                break;
            }
            if self.visited[node] {
                continue;
            }
            self.visited[node] = true;
            for (index, &(target, length)) in targets.iter().enumerate() {
                if target == node && best.is_none_or(|(_, best)| distance + length < best) {
                    best = Some((index, distance + length));
                }
            }
            for &index in &network.adjacency[node] {
                let edge = &network.edges[index];
                if !allowed(edge) {
                    continue;
                }
                let other = if edge.nodes[0] == node {
                    edge.nodes[1]
                } else {
                    edge.nodes[0]
                };
                if self.visited[other] {
                    continue;
                }
                self.relax(
                    network,
                    node,
                    other,
                    index,
                    edge.length + distance,
                    &mut queue,
                );
            }
        }
        let (target, _) = best?;
        let mut path = Path {
            length: 0.0,
            edges: Vec::new(),
        };
        let mut node = targets[target].0;
        while self.predecessors[node].0 != usize::MAX {
            let (edge, previous) = self.predecessors[node];
            path.edges.push(edge);
            path.length += network.edges[edge].length;
            node = previous;
        }
        path.edges.reverse();
        Some((origin[&node], target, path))
    }

    pub fn alternatives(
        &mut self,
        network: &Network,
        from: usize,
        to: usize,
        best: &Path,
        allowed: &impl Fn(&Edge) -> bool,
    ) -> Vec<Path> {
        let edges: HashSet<_> = best.edges.iter().copied().collect();
        if edges.is_empty() {
            return Vec::new();
        }
        // Any second route that differs is one, however many edges it shares: the route is then
        // trimmed to where the two run together (`shared_stretches`), not let through whole. One
        // 20 m beside it for 8 km and 300 m off for 2 km passed a median test (review of
        // 2026-12-04); two sharing nine of ten edges, their branches 80 m apart, passed a test of
        // the edges shared, which OSM's vertices alone could flip (review of 2026-12-05). With the
        // best route's edges at three times their length, a second route sharing its long trunk
        // and parting on a longer branch lost to the best again (a 9.5 km trunk, branches of 0.5
        // and 1.6 km: 30 against 30.1), so the branch was kept whole; at ten times it is found
        // (Sol 9 of the review of 2026-12-05: 355 such legs in France, 1,085 in India). Both are
        // searched, each route found a second one: the ten times' searched only where three found
        // none, a loop's deviation found at three hid the long branch (Grok 2 of the sixth
        // reading).
        let mut found: Vec<Path> = Vec::new();
        for penalty in [3.0, 10.0] {
            if let Some(alternative) = self.penalized(network, from, to, allowed, &edges, penalty) {
                let other: HashSet<_> = alternative.edges.iter().copied().collect();
                if alternative.length <= 1.2 * best.length
                    && other != edges
                    && found.iter().all(|path| path.edges != alternative.edges)
                {
                    found.push(alternative);
                }
            }
        }
        found
    }

    pub fn flood(&mut self, network: &Network, from: usize, bound: f64) -> Vec<(usize, f64)> {
        for node in self.touched.drain(..) {
            self.distances[node] = f64::INFINITY;
            self.visited[node] = false;
        }
        let mut queue = Queue::default();
        self.distances[from] = 0.0;
        self.touched.push(from);
        queue.push(0.0, from);
        let mut result = Vec::new();
        while let Some((distance, node)) = queue.pop() {
            if self.visited[node] {
                continue;
            }
            self.visited[node] = true;
            if distance > bound {
                continue;
            }
            result.push((node, distance));
            for &index in &network.adjacency[node] {
                let edge = &network.edges[index];
                let other = if edge.nodes[0] == node {
                    edge.nodes[1]
                } else {
                    edge.nodes[0]
                };
                if self.visited[other] {
                    continue;
                }
                let next = distance + edge.length;
                if next < self.distances[other] {
                    if self.distances[other].is_infinite() {
                        self.touched.push(other);
                    }
                    self.distances[other] = next;
                    queue.push(next, other);
                }
            }
        }
        result
    }
}

/// Where every one of `alternatives` runs together with `best`, on each of `best`'s edges as
/// fractions of it (all of each where there are none): the stretches shared with each, intersected.
pub fn shared_stretches(
    network: &Network,
    best: &Path,
    alternatives: &[Path],
) -> HashMap<usize, Vec<[f64; 2]>> {
    let mut shared: HashMap<usize, Vec<[f64; 2]>> = best
        .edges
        .iter()
        .map(|&edge| (edge, vec![[0.0, 1.0]]))
        .collect();
    for alternative in alternatives {
        let with = shared_with(network, best, alternative);
        for (edge, stretches) in shared.iter_mut() {
            let other = with.get(edge).map_or(&[][..], Vec::as_slice);
            let mut both = Vec::new();
            for a in stretches.iter() {
                for b in other {
                    let (from, to) = (a[0].max(b[0]), a[1].min(b[1]));
                    if to > from {
                        both.push([from, to]);
                    }
                }
            }
            *stretches = both;
        }
    }
    shared.retain(|_, stretches| !stretches.is_empty());
    shared
}

/// Where `alternative` runs together with `best`, on each of `best`'s edges as fractions of it:
/// all of an edge both take, and the stretches of one along which an edge of the alternative stays
/// within a line's widest gate (`parallel_geometry::RUNNING_TOGETHER`), measured as the corridor
/// partition measures a twin (`twin_tracks::abreast_stretch`), whatever the lines. Where two
/// nearly equal routes part, only these stretches are the train's: an edge that crosses the other
/// route at more than 20 degrees is not, and a line mapped in short edges is whole.
fn shared_with(
    network: &Network,
    best: &Path,
    alternative: &Path,
) -> HashMap<usize, Vec<[f64; 2]>> {
    let taken: HashSet<_> = alternative.edges.iter().copied().collect();
    let cells = EdgeCells::new(network, alternative.edges.iter().copied());
    let mut shared = HashMap::new();
    for &index in &best.edges {
        if taken.contains(&index) {
            shared.insert(index, vec![[0.0, 1.0]]);
            continue;
        }
        let track = &network.edges[index];
        let mut stretches: Vec<[f64; 2]> = cells
            .near(track)
            .into_iter()
            .filter_map(|other| {
                abreast_stretch(track, &network.edges[other], RUNNING_TOGETHER)
                    .map(|(stretch, _)| stretch)
            })
            .collect();
        stretches.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut merged: Vec<[f64; 2]> = Vec::new();
        for stretch in stretches {
            match merged.last_mut() {
                Some(last) if stretch[0] <= last[1] => last[1] = last[1].max(stretch[1]),
                _ => merged.push(stretch),
            }
        }
        if !merged.is_empty() {
            shared.insert(index, merged);
        }
    }
    shared
}
