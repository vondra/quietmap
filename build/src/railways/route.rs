//! Match ordered service observations to connected tracks, retaining every directed repeated passage.
use super::{
    network::{Edge, Network, detour_bound_m, distance_to_line, foot_parameter, project},
    parallel_geometry::same_line_limits,
    search::{Search, shared_stretches},
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub struct Visit {
    pub edge: usize,
    pub to_node: usize,
    pub from: f64,
    pub to: f64,
}
#[derive(Clone, Copy)]
struct Snap {
    edge: usize,
    fraction: f64,
    distance: f64,
}

/// A trip's shape keeps its legs to the tracks whose middles lie within this distance of it.
const SHAPE_CORRIDOR_M: f64 = 250.0;

/// A snap's place in a stable order: nearer first, then by its OSM piece, so that equally near
/// tracks are taken the same way whatever the order of the input rows.
fn snap_order(network: &Network, a: &Snap, b: &Snap) -> std::cmp::Ordering {
    a.distance
        .total_cmp(&b.distance)
        .then_with(|| network.osm_key(a.edge).cmp(&network.osm_key(b.edge)))
}

fn for_each_snap(
    network: &Network,
    point: [f64; 2],
    allowed: &impl Fn(&Edge) -> bool,
    mut visit_snap: impl FnMut(Snap),
) {
    for index in network.nearby(point, 300.0) {
        let edge = &network.edges[index];
        if !allowed(edge) {
            continue;
        }
        let (distance, fraction) = project(point, edge.points[0], edge.points[1]);
        if distance <= 300.0 {
            visit_snap(Snap {
                edge: index,
                fraction,
                distance,
            });
        }
    }
}

/// Each component's tracks at a stop: its nearest edge, then every other track of the same line
/// passing abreast of the stop (its foot on the track, a vertex included: held to the inside of an
/// edge, a track passing the stop at a vertex was none of its tracks; review of 2026-12-05), as far beyond the nearest and as near its heading as a
/// cross-section's tracks may lie, nearer first. A train stopping there may use any of its line's
/// tracks; held to the nearest, a leg between stops nearest to different tracks of a double line
/// was walked to a crossover and back (SNCF's Montceau-les-Mines to Blanzy, 3.4 km, over 25 km
/// through Montchanin; France round 2026-12-03). Another line's tracks beside it are not the
/// train's (Melbourne's Frankston trains walked on the Pakenham line's tracks; world count
/// 2026-12-03), nor one beside it mapped freight-only, which took the walk from the line's own
/// track (review of 2026-12-04); a freight-only track nearest the stop is still its track, for the
/// timetable stops a passenger train there (left out, it failed 2,412 Swiss legs). With
/// `any_line`, every passenger track of its rail type passing the stop, for a leg that no route
/// over its own line's tracks fits (`walk`).
fn snaps(
    network: &Network,
    point: [f64; 2],
    allowed: &impl Fn(&Edge) -> bool,
    any_line: bool,
) -> Vec<(usize, Vec<Snap>)> {
    let mut all = Vec::new();
    let mut components = Vec::<(usize, Snap)>::new();
    let mut indices = HashMap::new();
    for_each_snap(network, point, allowed, |snap| {
        all.push(snap);
        let component = network.components[network.edges[snap.edge].nodes[0]];
        let position = *indices.entry(component).or_insert_with(|| {
            let at = components.len();
            components.push((
                component,
                Snap {
                    distance: f64::INFINITY,
                    ..snap
                },
            ));
            at
        });
        let nearest = &components[position].1;
        if nearest.distance.is_infinite()
            || snap_order(network, &snap, nearest) == std::cmp::Ordering::Less
        {
            components[position].1 = snap;
        }
    });
    all.sort_by(|a, b| snap_order(network, a, b));
    components.sort_by(|a, b| snap_order(network, &a.1, &b.1));
    components
        .into_iter()
        .map(|(component, nearest)| {
            let line = &network.edges[nearest.edge];
            let mut tracks = vec![nearest];
            tracks.extend(all.iter().copied().filter(|snap| {
                let edge = &network.edges[snap.edge];
                snap.edge != nearest.edge
                    && network.components[edge.nodes[0]] == component
                    && super::parallel_tracks::carries_passengers(edge.traffic_mode)
                    && edge.rail_type == line.rail_type
                    && (-1e-9..=1.0 + 1e-9).contains(&foot_parameter(
                        point,
                        edge.points[0],
                        edge.points[1],
                    ))
                    && (any_line
                        || same_line_limits(
                            (&line.corridor, &line.corridor_name),
                            (&edge.corridor, &edge.corridor_name),
                        )
                        .is_some_and(|(lateral, heading)| {
                            snap.distance <= nearest.distance + lateral
                                && crossing_angle_deg(line, edge) < heading
                        }))
            }));
            (component, tracks)
        })
        .collect()
}

/// The angle between two edges' directions, from 0 to 90 degrees.
fn crossing_angle_deg(a: &Edge, b: &Edge) -> f64 {
    let direction = |edge: &Edge| {
        let [p, q] = edge.points;
        [
            crate::osm::geometry::wrapped_longitude_delta(p[1], q[1]) * p[0].to_radians().cos(),
            q[0] - p[0],
        ]
    };
    let (u, v) = (direction(a), direction(b));
    let cross = u[0] * v[1] - u[1] * v[0];
    let dot = u[0] * v[0] + u[1] * v[1];
    cross.abs().atan2(dot.abs()).to_degrees()
}

fn collect_snaps(
    network: &Network,
    point: [f64; 2],
    allowed: &impl Fn(&Edge) -> bool,
) -> Vec<Snap> {
    let mut out = Vec::new();
    for_each_snap(network, point, allowed, |snap| out.push(snap));
    out.sort_by(|a, b| snap_order(network, a, b));
    out
}

fn visit(network: &Network, edge: usize, from: f64, to: f64) -> Visit {
    let nodes = network.edges[edge].nodes;
    Visit {
        edge,
        to_node: nodes[usize::from(from < to)],
        from,
        to,
    }
}

pub(super) fn has_corridor_snap(network: &Network, point: [f64; 2], shape: &[[f64; 2]]) -> bool {
    let corridor = |edge: &Edge| {
        shape.is_empty() || distance_to_line(edge.midpoint(), shape) <= SHAPE_CORRIDOR_M
    };
    network.nearby(point, 300.0).into_iter().any(|index| {
        let edge = &network.edges[index];
        corridor(edge) && project(point, edge.points[0], edge.points[1]).0 <= 300.0
    })
}

fn corridor_fallback_pair(
    network: &Network,
    from: [f64; 2],
    to: [f64; 2],
    corridor: &impl Fn(&Edge) -> bool,
) -> Option<(Snap, Snap)> {
    let starts = collect_snaps(network, from, corridor);
    let ends = collect_snaps(network, to, corridor);
    if starts.is_empty() || ends.is_empty() {
        return None;
    }
    let mut best: Option<(Snap, Snap, f64)> = None;
    let consider = |best: &mut Option<(Snap, Snap, f64)>, s: Snap, e: Snap| {
        let sum = s.distance + e.distance;
        let better = best.is_none_or(|(bs, be, bd)| {
            sum.total_cmp(&bd)
                .then(network.osm_key(s.edge).cmp(&network.osm_key(bs.edge)))
                .then(network.osm_key(e.edge).cmp(&network.osm_key(be.edge)))
                .is_lt()
        });
        if better {
            *best = Some((s, e, sum));
        }
    };
    let end_by_edge: HashMap<usize, Snap> = ends.iter().map(|&e| (e.edge, e)).collect();
    for &s in &starts {
        if let Some(&e) = end_by_edge.get(&s.edge)
            && (s.fraction - e.fraction).abs() > 1e-12
        {
            consider(&mut best, s, e);
        }
    }
    let mut end_by_node: HashMap<usize, Vec<Snap>> = HashMap::new();
    for &e in &ends {
        let nodes = network.edges[e.edge].nodes;
        end_by_node.entry(nodes[0]).or_default().push(e);
        if nodes[1] != nodes[0] {
            end_by_node.entry(nodes[1]).or_default().push(e);
        }
    }
    let mut families = Vec::new();
    for &s in &starts {
        let fam = network.edges[s.edge].family();
        if !families.contains(&fam) {
            families.push(fam);
        }
    }
    for fam in families {
        let allowed = |edge: &Edge| {
            (edge.traversal_only || fam == 0 || edge.family() == fam) && corridor(edge)
        };
        let mut comp_of: HashMap<usize, usize> = HashMap::new();
        let mut comp_ends: Vec<[Option<Snap>; 2]> = Vec::new();
        for &s in &starts {
            if network.edges[s.edge].family() != fam {
                continue;
            }
            if best.is_some_and(|(_, _, bd)| s.distance > bd) {
                break;
            }
            let se = &network.edges[s.edge];
            let comp = if let Some(&c) = comp_of.get(&se.nodes[0]) {
                c
            } else {
                let c = comp_ends.len();
                let mut stack = Vec::new();
                for node in se.nodes {
                    if comp_of.insert(node, c).is_none() {
                        stack.push(node);
                    }
                }
                let mut top: [Option<Snap>; 2] = [None; 2];
                while let Some(u) = stack.pop() {
                    if let Some(candidates) = end_by_node.get(&u) {
                        for &e in candidates {
                            if top.iter().flatten().any(|b| b.edge == e.edge) {
                                continue;
                            }
                            let better = |slot: Option<Snap>| {
                                slot.is_none_or(|b| {
                                    e.distance
                                        .total_cmp(&b.distance)
                                        .then(network.osm_key(e.edge).cmp(&network.osm_key(b.edge)))
                                        .is_lt()
                                })
                            };
                            if better(top[0]) {
                                top[1] = top[0];
                                top[0] = Some(e);
                            } else if better(top[1]) {
                                top[1] = Some(e);
                            }
                        }
                    }
                    for &edge_idx in &network.adjacency[u] {
                        let edge = &network.edges[edge_idx];
                        if !allowed(edge) {
                            continue;
                        }
                        let v = if edge.nodes[0] == u {
                            edge.nodes[1]
                        } else {
                            edge.nodes[0]
                        };
                        if comp_of.insert(v, c).is_none() {
                            stack.push(v);
                        }
                    }
                }
                comp_ends.push(top);
                c
            };
            if let Some(e) = comp_ends[comp]
                .into_iter()
                .flatten()
                .find(|e| e.edge != s.edge)
            {
                consider(&mut best, s, e);
            }
        }
    }
    best.map(|(s, e, _)| (s, e))
}

/// A visit's parts on the stretches of its edge in `covered` (fractions, ascending), in the
/// visit's direction.
fn covered_parts(visit: Visit, covered: &[[f64; 2]]) -> Vec<Visit> {
    let (low, high) = (visit.from.min(visit.to), visit.from.max(visit.to));
    let mut parts: Vec<Visit> = covered
        .iter()
        .filter_map(|&[a, b]| {
            let (from, to) = (a.max(low), b.min(high));
            (to > from).then_some(if visit.from <= visit.to {
                Visit { from, to, ..visit }
            } else {
                Visit {
                    from: to,
                    to: from,
                    ..visit
                }
            })
        })
        .collect();
    if visit.from > visit.to {
        parts.reverse();
    }
    parts
}

/// The cheapest walk from one of a stop's tracks to one of the next stop's that keeps some running
/// track within the detour bound, every candidate priced alike, each end at its distance from its
/// stop (off the track, then along it): the stretch between two of the tracks on one edge, which no
/// junction interrupts (a search between the edge's ends could only add a reversal at one of them);
/// the route one search finds from every end of the start tracks to every end of the end tracks;
/// and, where that route is longer than the bound or no candidate fits, the route between each pair
/// of tracks (a 12.04 km route from the nearest tracks refused a leg that a 11.98 km one 40 m away
/// fitted, on the stops' own line and, held to the nearest track of each line, on the lines beside;
/// reviews of 2026-12-04 and 2026-12-05). Without a shape, a second route nearly as short leaves
/// the train only the stretches both run together, and the bound holds what is kept, so a tail one
/// route alone takes cannot refuse the trunk both share. The stretch on one edge, once taken before
/// any pricing, walked a siding 200 m off both stops past the line 20 m off, and where both stops
/// fell on one point walked nothing (review of 2026-12-05). A walk fits where it keeps running
/// track and its length, its links included, is within the bound: a stretch on a traversal-only
/// link, which claims no train, fitted and kept the pairs from being tried, and a route that kept
/// nothing tried no pair (Sol 5 of the sixth reading); with the bound held to running track too, a
/// nearer component's 5.3 km walk through 367 m of crossovers fitted a 5 km bound before the 1.35
/// km route beside it was tried (Frankfurt's 63 trains a day; Sol 5 of the final reading of round
/// 7). Tried only where nothing fitted, the pairs left a leg on a siding's stretch where the route
/// from the nearest tracks was refused and another pair fitted more cheaply (Grok 3 of the final
/// reading).
fn shortest_between(
    network: &Network,
    search: &mut Search,
    (starts, ends): (&[Snap], &[Snap]),
    shape: &[[f64; 2]],
    corridor: &impl Fn(&Edge) -> bool,
    detour_bound: f64,
) -> Result<(Vec<Visit>, f64), &'static str> {
    let walked = |visits: &[Visit]| -> f64 {
        visits
            .iter()
            .map(|visit| (visit.to - visit.from).abs() * network.edges[visit.edge].length)
            .sum()
    };
    let take = |cheapest: &mut Option<(Vec<Visit>, f64)>,
                (visits, kept, cost): (Vec<Visit>, f64, f64)| {
        if kept > 0.0
            && walked(&visits) <= detour_bound
            && cheapest.as_ref().is_none_or(|(_, best)| cost < *best)
        {
            *cheapest = Some((visits, cost));
        }
    };
    let mut cheapest = None;
    for start in starts {
        for end in ends.iter().filter(|end| end.edge == start.edge) {
            let along = (end.fraction - start.fraction).abs() * network.edges[start.edge].length;
            let kept = network.edges[start.edge].running_m(end.fraction - start.fraction);
            let stretch = visit(network, start.edge, start.fraction, end.fraction);
            let cost = start.distance + end.distance + along;
            take(&mut cheapest, (vec![stretch], kept, cost));
        }
    }
    let Some(route) = route_between(network, search, (starts, ends), shape, corridor) else {
        return cheapest.ok_or("disconnected");
    };
    let refused = walked(&route.0) > detour_bound;
    take(&mut cheapest, route);
    if refused || cheapest.is_none() {
        for start in starts {
            for end in ends {
                let pair = (std::slice::from_ref(start), std::slice::from_ref(end));
                if let Some(route) = route_between(network, search, pair, shape, corridor) {
                    take(&mut cheapest, route);
                }
            }
        }
    }
    cheapest.ok_or(if refused { "detour" } else { "disconnected" })
}

/// The shortest route from a track at the first stop to one at the second, its stretches kept
/// where a second route nearly as short parts from it, the metres it keeps, and its cost with the
/// stops' distances from their tracks.
fn route_between(
    network: &Network,
    search: &mut Search,
    (starts, ends): (&[Snap], &[Snap]),
    shape: &[[f64; 2]],
    corridor: &impl Fn(&Edge) -> bool,
) -> Option<(Vec<Visit>, f64, f64)> {
    let family = network.edges[starts[0].edge].family();
    let allowed = |edge: &Edge| {
        (edge.traversal_only || family == 0 || edge.family() == family) && corridor(edge)
    };
    let approach = |snap: &Snap, node: usize| {
        let edge = &network.edges[snap.edge];
        (snap.fraction - if node == edge.nodes[0] { 0.0 } else { 1.0 }).abs() * edge.length
    };
    let ends_of = |snaps: &[Snap]| -> Vec<(usize, f64)> {
        snaps
            .iter()
            .flat_map(|snap| {
                network.edges[snap.edge]
                    .nodes
                    .map(|node| (node, snap.distance + approach(snap, node)))
            })
            .collect()
    };
    let (sources, targets) = (ends_of(starts), ends_of(ends));
    let (source, target, path) = search.shortest_among(network, &sources, &targets, &allowed)?;
    let cost = sources[source].1 + path.length + targets[target].1;
    let (u, v) = (sources[source].0, targets[target].0);
    let (start, end) = (starts[source / 2], ends[target / 2]);
    let (first, last) = (&network.edges[start.edge], &network.edges[end.edge]);
    let mut visits = Vec::new();
    let mut node = u;
    for &index in &path.edges {
        let edge = &network.edges[index];
        let forward = edge.nodes[0] == node;
        visits.push(visit(
            network,
            index,
            if forward { 0.0 } else { 1.0 },
            if forward { 1.0 } else { 0.0 },
        ));
        node = if forward {
            edge.nodes[1]
        } else {
            edge.nodes[0]
        };
    }
    // The second route is searched between the same end nodes, so each stop's approach to them
    // lies on both routes and is kept whole.
    let mut approaches = [None, None];
    let from_parameter = if u == first.nodes[0] { 0.0 } else { 1.0 };
    if visits.first().is_some_and(|row| row.edge == start.edge) {
        visits[0].from = start.fraction;
    } else {
        approaches[0] = Some(Visit {
            edge: start.edge,
            to_node: u,
            from: start.fraction,
            to: from_parameter,
        });
    }
    let to_parameter = if v == last.nodes[0] { 0.0 } else { 1.0 };
    if visits.last().is_some_and(|row| row.edge == end.edge) {
        visits.last_mut().unwrap().to = end.fraction;
    } else {
        approaches[1] = Some(Visit {
            edge: end.edge,
            to_node: if v == last.nodes[0] {
                last.nodes[1]
            } else {
                last.nodes[0]
            },
            from: to_parameter,
            to: end.fraction,
        });
    }
    // A second route nearly as short that parts from this one leaves the train's way unknown
    // where they part, not where they run together (SNCF's Lyon to Paris was refused over all
    // its 425 km, 336 of them on the high-speed line both routes take; France round 2026-12-03).
    if shape.is_empty()
        && let Some(alternative) = search.alternative(network, u, v, &path, &allowed)
    {
        let shared = shared_stretches(network, &path, &alternative);
        visits = visits
            .into_iter()
            .flat_map(|visit| {
                covered_parts(visit, shared.get(&visit.edge).map_or(&[], Vec::as_slice))
            })
            .collect();
    }
    let visits: Vec<Visit> = approaches[0]
        .into_iter()
        .chain(visits)
        .chain(approaches[1])
        .collect();
    let kept: f64 = visits
        .iter()
        .map(|visit| network.edges[visit.edge].running_m(visit.to - visit.from))
        .sum();
    Some((visits, kept, cost))
}

pub fn walk(
    network: &Network,
    search: &mut Search,
    from: [f64; 2],
    to: [f64; 2],
    shape: &[[f64; 2]],
) -> Result<Vec<Visit>, &'static str> {
    let corridor = |edge: &Edge| {
        shape.is_empty() || distance_to_line(edge.midpoint(), shape) <= SHAPE_CORRIDOR_M
    };
    let starts = snaps(network, from, &corridor, false);
    let ends = snaps(network, to, &corridor, false);
    if starts.is_empty() || ends.is_empty() {
        return Err("snap");
    }
    let stations = [from, to];
    let detour_bound = detour_bound_m(if shape.is_empty() { &stations } else { shape });
    let mut refused = false;
    for (start, end) in shared_components(network, &starts, &ends) {
        match shortest_between(
            network,
            search,
            (start, end),
            shape,
            &corridor,
            detour_bound,
        ) {
            Ok((visits, _)) => return Ok(visits),
            Err(err) => refused |= err == "detour",
        }
    }
    if !shape.is_empty()
        && let Some((start, end)) = corridor_fallback_pair(network, from, to, &corridor)
    {
        match shortest_between(
            network,
            search,
            (&[start], &[end]),
            shape,
            &corridor,
            detour_bound,
        ) {
            Ok((visits, _)) => return Ok(visits),
            Err(err) => refused |= err == "detour",
        }
    }
    // No route over the stops' own lines fits: the cheapest from any passenger track passing
    // each stop, within the bound. A refused leg leaves its track at the prior, the larger
    // error, and where another line's track lies nearest a stop's point the train runs on the
    // line beside it: Berlin Hbf's north-south tunnel under the Stadtbahn sent the trains to Zoo
    // 10.1 km round the Ringbahn, Varese's Ferrovienord track 28 m off the stop those of the
    // state line's platform 67 m off; once trimmed under the bound and drawn there, then
    // refused (review of 2026-12-04, the rule decided by the coordinator).
    // The cheapest that fits over every component the stops share: the first component that
    // fitted missed a shorter route that fitted (review of 2026-12-05).
    let starts = snaps(network, from, &corridor, true);
    let ends = snaps(network, to, &corridor, true);
    let mut cheapest: Option<(Vec<Visit>, f64)> = None;
    for (start, end) in shared_components(network, &starts, &ends) {
        match shortest_between(
            network,
            search,
            (start, end),
            shape,
            &corridor,
            detour_bound,
        ) {
            Ok((visits, cost)) => {
                if cheapest.as_ref().is_none_or(|(_, best)| cost < *best) {
                    cheapest = Some((visits, cost));
                }
            }
            Err(err) => refused |= err == "detour",
        }
    }
    if let Some((visits, _)) = cheapest {
        return Ok(visits);
    }
    Err(if refused { "detour" } else { "disconnected" })
}

/// The stops' tracks in each component both reach, nearest first: a leg the bound refuses on the
/// nearest tracks' network may fit on another's (review of 2026-12-04).
fn shared_components<'a>(
    network: &Network,
    starts: &'a [(usize, Vec<Snap>)],
    ends: &'a [(usize, Vec<Snap>)],
) -> Vec<(&'a [Snap], &'a [Snap])> {
    let mut pairs: Vec<(&[Snap], &[Snap])> = starts
        .iter()
        .filter_map(|(component, start)| {
            let (_, end) = ends.iter().find(|(candidate, _)| candidate == component)?;
            Some((start.as_slice(), end.as_slice()))
        })
        .collect();
    pairs.sort_by(|a, b| {
        (a.0[0].distance + a.1[0].distance)
            .total_cmp(&(b.0[0].distance + b.1[0].distance))
            .then_with(|| {
                network
                    .osm_key(a.0[0].edge)
                    .cmp(&network.osm_key(b.0[0].edge))
            })
    });
    pairs
}

pub fn stitch(visits: &mut Vec<Visit>, mut next: Vec<Visit>) {
    if let (Some(previous), Some(first)) = (visits.last_mut(), next.first())
        && previous.edge == first.edge
        && previous.to_node == first.to_node
        && (previous.to - first.from).abs() < 1e-9
    {
        previous.to = first.to;
        next.remove(0);
    }
    visits.extend(next);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::railways::network::distance;

    fn push_edge(net: &mut Network, a: usize, b: usize, way: i64, rail_type: u8) {
        let len = distance(net.nodes[a], net.nodes[b]);
        net.edges.push(Edge {
            nodes: [a, b],
            points: [net.nodes[a], net.nodes[b]],
            length: len,
            way,
            segment: 0,
            square: [100, 100],
            extent: [0.0, len],
            rail_type,
            usage: 0,
            traffic_mode: 0,
            country: *b"US",
            corridor: "main".into(),
            corridor_name: String::new(),
            traversal_only: false,
        });
    }

    /// Two stops midway between two lines of distinct refs 11 m apart walk the same line whatever
    /// the order of the input rows, where the first edge met took the leg.
    #[test]
    fn equally_near_lines_are_taken_whatever_the_row_order() {
        let walked = |order: [usize; 2]| {
            let mut net = Network::default();
            // Each line in 0.005-degree pieces of its own nodes; the two meet nowhere.
            let lines = [(45.0, 10, "A"), (45.0001, 20, "B")];
            for index in order {
                let (latitude, way, reference) = lines[index];
                let first = net.nodes.len();
                net.nodes
                    .extend((0..9).map(|step| [latitude, 3.99 + 0.005 * f64::from(step)]));
                for step in 0..8 {
                    push_edge(&mut net, first + step, first + step + 1, way, 0);
                    let edge = net.edges.last_mut().unwrap();
                    edge.corridor = reference.into();
                    edge.segment = step as i16;
                }
            }
            net.index();
            let mut search = Search::new(net.nodes.len());
            walk(&net, &mut search, [45.00005, 4.0], [45.00005, 4.02], &[])
                .expect("a line")
                .iter()
                .map(|visit| net.edges[visit.edge].way)
                .collect::<Vec<i64>>()
        };
        assert_eq!(walked([0, 1]), walked([1, 0]));
    }

    /// Two stations 550 m apart whose own track is missing from the network: the only route runs
    /// 11 km away and back, which would put the leg's trains on another line (SNCF's Banyuls to
    /// Cerbère, 5.5 km apart, walked over 126 km). The leg is refused as the station-pair walk
    /// refuses such a pair; a route within the bound is still walked.
    #[test]
    fn a_leg_is_not_walked_over_other_lines_beyond_the_station_pair_detour_bound() {
        let mut net = Network::default();
        net.nodes = vec![
            [42.48, 3.12],   // 0: the first station's track end
            [42.48, 3.1267], // 1: the second station's track end, 550 m east
            [42.53, 3.12],   // 2: 5.6 km north of the first
            [42.53, 3.1267], // 3: 5.6 km north of the second
        ];
        push_edge(&mut net, 0, 2, 1, 0);
        push_edge(&mut net, 2, 3, 2, 0);
        push_edge(&mut net, 3, 1, 3, 0);
        net.index();
        let mut search = Search::new(net.nodes.len());
        let (from, to) = ([42.4801, 3.12], [42.4801, 3.1267]);
        assert_eq!(walk(&net, &mut search, from, to, &[]).err(), Some("detour"));
        let north = ([42.5299, 3.12], [42.5299, 3.1267]);
        assert!(walk(&net, &mut search, north.0, north.1, &[]).is_ok());
    }

    /// A double line whose tracks, 5.6 m apart, meet only 8 and 9 km away from two stations 3 km
    /// apart, the first nearer one track and the second nearer the other: the train runs along
    /// one of the line's tracks between them, not to a crossover and back.
    #[test]
    fn a_leg_between_stops_nearest_to_different_tracks_runs_on_one_of_them() {
        let mut net = Network::default();
        net.nodes = vec![[45.0, 4.0], [45.0, 4.26]]; // 0, 1: the crossovers, 20 km apart
        net.nodes
            .extend((1..13).map(|step| [45.0, 4.0 + 0.02 * f64::from(step)])); // 2-13: track A
        net.nodes
            .extend((1..13).map(|step| [45.00005, 4.0 + 0.02 * f64::from(step)])); // 14-25: track B
        let a: Vec<usize> = std::iter::once(0).chain(2..14).chain([1]).collect();
        let b: Vec<usize> = std::iter::once(0).chain(14..26).chain([1]).collect();
        for (way, nodes) in [(1, a), (2, b)] {
            for pair in nodes.windows(2) {
                push_edge(&mut net, pair[0], pair[1], way, 0);
            }
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(&net, &mut search, [44.99999, 4.101], [45.00006, 4.139], &[])
            .expect("a walk along the line");
        let walked: f64 = visits
            .iter()
            .map(|visit| (visit.to - visit.from).abs() * net.edges[visit.edge].length)
            .sum();
        assert!((walked - 2987.0).abs() < 10.0, "walked {walked} m");
        let ways: std::collections::HashSet<i64> = visits
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        assert_eq!(ways.len(), 1);
    }

    /// Two stops 200 m apart on a passenger track with a vertex between them, and a freight-only
    /// track of the same line 40 m beside them in one edge, joined to the passenger track beyond
    /// both: the train walks its own track, where the freight-only edge took both stops and the
    /// walk before any search (review of 2026-12-04).
    #[test]
    fn a_passenger_walk_starts_on_no_freight_only_track() {
        let mut net = Network::default();
        net.nodes = vec![
            [45.0, 3.999],      // 0: the passenger track before the stops
            [45.0, 4.0],        // 1
            [45.0, 4.00127],    // 2: the vertex between the stops
            [45.0, 4.00254],    // 3
            [45.0, 4.0035],     // 4: the passenger track beyond the stops
            [45.00036, 3.9995], // 5: the freight-only track
            [45.00036, 4.003],  // 6
        ];
        for (way, a, b) in [
            (1, 0, 1),
            (1, 1, 2),
            (1, 2, 3),
            (1, 3, 4),
            (2, 0, 5),
            (3, 5, 6),
            (4, 6, 4),
        ] {
            push_edge(&mut net, a, b, way, 0);
        }
        net.edges[5].traffic_mode = 2;
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            &net,
            &mut search,
            [44.99999, 4.0003],
            [44.99999, 4.0023],
            &[],
        )
        .expect("a walk on the passenger track");
        assert!(visits.iter().all(|visit| net.edges[visit.edge].way == 1));
    }

    /// Two stops on the only track there, mapped freight-only: the timetable stops passenger trains
    /// on it, so the train walks it, where leaving every freight-only track out of a stop's tracks
    /// failed 2,412 Swiss legs and 204 German ones (review of 2026-12-04).
    #[test]
    fn a_passenger_walk_takes_the_freight_only_track_nearest_its_stops() {
        let mut net = Network::default();
        net.nodes = vec![[45.0, 3.999], [45.0, 4.00127], [45.0, 4.0035]];
        push_edge(&mut net, 0, 1, 1, 0);
        push_edge(&mut net, 1, 2, 1, 0);
        for edge in &mut net.edges {
            edge.traffic_mode = 2;
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            &net,
            &mut search,
            [44.99999, 4.0003],
            [44.99999, 4.0023],
            &[],
        )
        .expect("a walk on the freight-only track");
        assert!(!visits.is_empty());
    }

    /// Two legs walked on one edge, over 0.1-0.2 and 0.8-0.9, with a failed leg between them: the
    /// visits stay two, where they were stitched into one over 0.1-0.9 (review of 2026-12-04).
    #[test]
    fn legs_with_a_gap_between_them_are_not_stitched_across_it() {
        let visit = |from, to| Visit {
            edge: 0,
            to_node: 1,
            from,
            to,
        };
        let mut visits = vec![visit(0.1, 0.2)];
        stitch(&mut visits, vec![visit(0.8, 0.9)]);
        assert_eq!(visits.len(), 2);
        stitch(&mut visits, vec![visit(0.9, 0.95)]);
        assert_eq!(visits.len(), 2);
    }

    /// Two stops 4 km apart, the bound 12 km: the route from the tracks nearest them is 12.04 km,
    /// another of the line 40 m off 11.98 km. The leg takes the one that fits, where the bound
    /// refused the leg on the cheapest route and no other was tried (review of 2026-12-04).
    #[test]
    fn a_leg_takes_the_cheapest_route_within_the_bound() {
        let mut net = Network::default();
        let east = |metres: f64| metres / (111_320.0 * 45f64.to_radians().cos());
        let north = |metres: f64| metres / 110_540.0;
        let (west, far) = (4.0, 4.0 + east(4000.0));
        for (way, offset, rise, inset) in [(1, 0.0, 4020.0, 0.002), (2, -40.0, 3990.0, 0.0025)] {
            let base = 45.0 + north(offset);
            let first = net.nodes.len();
            net.nodes.extend([
                [base, west - 0.002],
                [base, west + inset],
                [base + north(rise), west + inset],
                [base + north(rise), far - inset],
                [base, far - inset],
                [base, far + 0.002],
            ]);
            for node in first..first + 5 {
                push_edge(&mut net, node, node + 1, way, 0);
            }
        }
        push_edge(&mut net, 0, 6, 3, 0);
        push_edge(&mut net, 5, 11, 4, 0);
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            &net,
            &mut search,
            [45.0 - north(0.5), west],
            [45.0 - north(0.5), far],
            &[],
        )
        .expect("a route within the bound");
        let walked: f64 = visits
            .iter()
            .map(|visit| (visit.to - visit.from).abs() * net.edges[visit.edge].length)
            .sum();
        assert!(walked <= 12_000.0, "walked {walked} m");
    }

    /// A stop on the crossing of two lines on two levels, the nearest track the one below, whose only
    /// way to the next stop, 3.1 km along the line above, loops 11 km round: the leg runs on the
    /// line above, 8 m off the stop, where it was refused, or, trimmed under the bound, drawn
    /// round the loop (Berlin Hbf to Zoo; review of 2026-12-04).
    #[test]
    fn a_leg_no_route_over_its_nearest_line_fits_takes_the_line_beside_the_stop() {
        let mut net = Network::default();
        let above = 45.00007;
        net.nodes = vec![[44.995, 4.0], [45.03, 4.0], [45.03, 3.95]]; // 0-2: below, then the loop
        net.nodes
            .extend([3.95, 3.96, 3.97, 3.98, 3.99, 4.002].map(|longitude| [above, longitude])); // 3-8
        for (way, a, b, line) in [
            (1, 0, 1, "below"),
            (2, 1, 2, "loop"),
            (3, 2, 3, "loop"),
            (4, 3, 4, "above"),
            (4, 4, 5, "above"),
            (4, 5, 6, "above"),
            (4, 6, 7, "above"),
            (4, 7, 8, "above"),
        ] {
            push_edge(&mut net, a, b, way, 0);
            net.edges.last_mut().unwrap().corridor = line.into();
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(&net, &mut search, [45.0, 4.0], [45.0, 3.965], &[])
            .expect("a walk on the line above");
        assert!(
            visits.iter().all(|visit| net.edges[visit.edge].way == 4),
            "{:?}",
            visits
                .iter()
                .map(|visit| net.edges[visit.edge].way)
                .collect::<Vec<_>>()
        );
    }

    /// A line of `corridor` past two stops 4 km apart at latitude 45, `offset` metres north of them:
    /// a stub either side of each stop joined by a detour `rise` metres north (south if negative),
    /// its route between the stops 4 km and twice the rise; its far west node, 2.4 km west of the
    /// first stop, for a link to another line.
    fn detour_line(net: &mut Network, way: i64, corridor: &str, offset: f64, rise: f64) -> usize {
        let east = |metres: f64| metres / (111_320.0 * 45f64.to_radians().cos());
        let north = |metres: f64| metres / 110_540.0;
        let (west, far) = (4.0, 4.0 + east(4000.0));
        let base = 45.0 + north(offset);
        let first = net.nodes.len();
        net.nodes.extend([
            [base, west - 0.03],
            [base, west + 0.002],
            [base + north(rise), west + 0.002],
            [base + north(rise), far - 0.002],
            [base, far - 0.002],
            [base, far + 0.002],
        ]);
        for node in first..first + 5 {
            push_edge(net, node, node + 1, way, 0);
            net.edges.last_mut().unwrap().corridor = corridor.into();
        }
        first
    }

    /// The any-track fallback takes the cheapest route that fits the 12 km bound of two stops 4 km
    /// apart, whose own line's route does not (review of 2026-12-05). In one network: the line
    /// beside the stops runs 12.05 km, another 300 m off 11.5 km, dearer with its snaps, where the
    /// cheapest alone was tried and the leg refused. Across two networks: one line 20 m off fits
    /// at 11 km, another 60 m off at 4.2 km, where the first network that fitted was taken.
    #[test]
    fn the_any_track_fallback_takes_the_cheapest_route_that_fits() {
        let north = |metres: f64| metres / 110_540.0;
        let far = 4.0 + 4000.0 / (111_320.0 * 45f64.to_radians().cos());
        let (from, to) = ([45.0 - north(0.5), 4.0], [45.0 - north(0.5), far]);
        let walked_ways = |net: &Network| {
            let mut search = Search::new(net.nodes.len());
            let mut ways: Vec<i64> = walk(net, &mut search, from, to, &[])
                .expect("a route within the bound")
                .iter()
                .map(|visit| net.edges[visit.edge].way)
                .collect();
            ways.dedup();
            ways
        };
        let mut one = Network::default();
        let x = detour_line(&mut one, 1, "X", 0.0, 4025.0);
        let y = detour_line(&mut one, 2, "Y", -300.0, -3750.0);
        push_edge(&mut one, x, y, 3, 0);
        one.index();
        assert_eq!(walked_ways(&one), vec![2]);
        let mut two = Network::default();
        let own = detour_line(&mut two, 1, "O", 0.0, 4500.0);
        let x = detour_line(&mut two, 2, "X", 20.0, 3500.0);
        push_edge(&mut two, own, x, 3, 0);
        let z = detour_line(&mut two, 4, "Z", -50.0, -4500.0);
        let y = detour_line(&mut two, 5, "Y", -60.0, -100.0);
        push_edge(&mut two, z, y, 6, 0);
        two.index();
        assert_eq!(walked_ways(&two), vec![5]);
    }

    /// The any-track fallback tries every track of a line beside the stops: two stops 4 km apart
    /// whose own line runs 13 km, the bound 12 km, and another line's two tracks linked far west,
    /// the nearer 10 m off running 12.04 km and the other 50 m off 11.98 km. The leg runs on the
    /// second, where held to the nearest track of each line it was refused (review of
    /// 2026-12-05).
    #[test]
    fn the_any_track_fallback_tries_every_track_of_a_line() {
        let north = |metres: f64| metres / 110_540.0;
        let far = 4.0 + 4000.0 / (111_320.0 * 45f64.to_radians().cos());
        let mut net = Network::default();
        let own = detour_line(&mut net, 1, "O", 0.0, 4500.0);
        let near = detour_line(&mut net, 2, "X", 10.0, 4020.0);
        let other = detour_line(&mut net, 3, "X", 50.0, 3990.0);
        push_edge(&mut net, own, near, 4, 0);
        push_edge(&mut net, near, other, 5, 0);
        net.index();
        let mut search = Search::new(net.nodes.len());
        let from_to = ([45.0 - north(0.5), 4.0], [45.0 - north(0.5), far]);
        let mut ways: Vec<i64> = walk(&net, &mut search, from_to.0, from_to.1, &[])
            .expect("a route within the bound")
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        ways.dedup();
        assert_eq!(ways, vec![3]);
    }

    /// The stretch between two stops on one edge is priced with the other routes. Two stops 4 km
    /// apart whose own line runs 13 km take the line 20 m off, not a siding 200 m off whose one
    /// edge passes both; and two stops 400 m apart take that line, not a track crossing it midway,
    /// onto one point of which both project, where the first stretch on one edge was taken
    /// unpriced and that one walked nothing (review of 2026-12-05).
    #[test]
    fn the_stretch_on_one_edge_is_priced_with_the_other_routes() {
        let east = |metres: f64| metres / (111_320.0 * 45f64.to_radians().cos());
        let north = |metres: f64| metres / 110_540.0;
        let walked = |apart: f64, rise: f64, crossing: bool| {
            let far = 4.0 + east(apart);
            let mut net = Network::default();
            let own = detour_line(&mut net, 1, "O", 0.0, rise);
            let line = net.nodes.len();
            net.nodes.extend([
                [45.0 + north(20.0), 3.995],
                [45.0 + north(20.0), 4.0 + east(0.5 * apart)],
                [45.0 + north(20.0), far + 0.005],
            ]);
            push_edge(&mut net, line, line + 1, 2, 0);
            push_edge(&mut net, line + 1, line + 2, 2, 0);
            let extra = net.nodes.len();
            net.nodes.extend(if crossing {
                [
                    [45.0 - north(150.0), 4.0 + east(0.5 * apart)],
                    [45.0 + north(150.0), 4.0 + east(0.5 * apart)],
                ]
            } else {
                [
                    [45.0 + north(200.0), 3.995],
                    [45.0 + north(200.0), far + 0.005],
                ]
            });
            push_edge(&mut net, extra, extra + 1, 3, 0);
            push_edge(&mut net, own, line, 4, 0);
            push_edge(&mut net, line, extra, 5, 0);
            for edge in &mut net.edges[5..] {
                edge.corridor = format!("W{}", edge.way);
            }
            net.index();
            let mut search = Search::new(net.nodes.len());
            let stops = ([45.0 - north(0.5), 4.0], [45.0 - north(0.5), far]);
            let mut ways: Vec<i64> = walk(&net, &mut search, stops.0, stops.1, &[])
                .expect("a route within the bound")
                .iter()
                .map(|visit| net.edges[visit.edge].way)
                .collect();
            ways.dedup();
            ways
        };
        assert_eq!(walked(4000.0, 4500.0, false), vec![2]);
        assert_eq!(walked(400.0, 1800.0, true), vec![2]);
    }

    /// Two routes between stops 10 km apart sharing a 9.5 km trunk, then parting on branches of 0.5
    /// and 1.6 km: the leg keeps the trunk alone, where the second route, 11.1 km and within 1.2
    /// times the first, was never found (three times the trunk outweighed the longer branch, 30
    /// against 30.1 km) and the shorter branch was kept whole (Sol 9 of the review of 2026-12-05).
    #[test]
    fn a_second_route_sharing_a_long_trunk_is_found() {
        let east = |metres: f64| 4.0 + metres / (111_320.0 * 45f64.to_radians().cos());
        let north = |metres: f64| 45.0 + metres / 110_540.0;
        let mut net = Network::default();
        net.nodes = vec![
            [45.0, east(-200.0)],
            [45.0, east(0.0)],
            [45.0, east(9500.0)],
            [45.0, east(10_000.0)],
            [45.0, east(10_200.0)],
            [north(550.0), east(9500.0)],
            [north(550.0), east(10_000.0)],
        ];
        for (way, a, b) in [
            (1, 0, 1),
            (2, 1, 2),
            (3, 2, 3),
            (4, 3, 4),
            (5, 2, 5),
            (5, 5, 6),
            (5, 6, 3),
        ] {
            push_edge(&mut net, a, b, way, 0);
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let stop = |metres: f64| [45.0 - 0.000005, east(metres)];
        let ways: Vec<i64> = walk(&net, &mut search, stop(-100.0), stop(10_100.0), &[])
            .expect("a walk")
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        assert!(ways.contains(&2) && !ways.contains(&3), "{ways:?}");
    }

    /// Two stops 400 m apart on one edge of a traversal-only link 5 m off, the line's track 20 m
    /// off in two edges: the leg runs on the track, where the stretch on the link, which claims
    /// no train, fitted as the cheapest and the leg emitted nothing (Sol 5 of the sixth reading).
    #[test]
    fn a_stretch_on_a_traversal_only_link_keeps_no_track() {
        let east = |metres: f64| 4.0 + metres / (111_320.0 * 45f64.to_radians().cos());
        let north = |metres: f64| 45.0 + metres / 110_540.0;
        let mut net = Network::default();
        net.nodes = vec![
            [north(5.0), east(-390.0)],
            [north(5.0), east(790.0)],
            [north(20.0), east(-390.0)],
            [north(20.0), east(200.0)],
            [north(20.0), east(790.0)],
        ];
        push_edge(&mut net, 0, 1, 1, 0);
        net.edges[0].traversal_only = true;
        push_edge(&mut net, 2, 3, 2, 0);
        push_edge(&mut net, 3, 4, 2, 0);
        push_edge(&mut net, 0, 2, 3, 0);
        net.index();
        let mut search = Search::new(net.nodes.len());
        let stops = ([45.0, east(0.0)], [45.0, east(400.0)]);
        let ways: Vec<i64> = walk(&net, &mut search, stops.0, stops.1, &[])
            .expect("a walk on the track")
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        assert!(ways.contains(&2) && !ways.contains(&1), "{ways:?}");
    }

    /// Stops 400 m apart, a 3 km bound: their nearest tracks join each other only through 3.4 km of
    /// crossovers, and a track 20 m off runs between them: the leg takes that track, where held to
    /// its 20 m of running track the walk through the crossovers fitted first (Sol 5 of the final
    /// reading of round 7).
    #[test]
    fn a_walk_through_crossovers_beyond_the_bound_does_not_fit() {
        let east = |metres: f64| 4.0 + metres / (111_320.0 * 45f64.to_radians().cos());
        let at = |north: f64, along: f64| [45.0 + north / 110_540.0, east(along)];
        let mut net = Network::default();
        net.nodes = vec![
            at(5.0, -10.0),
            at(5.0, 10.0),
            at(5.0, 390.0),
            at(5.0, 410.0),
            at(1505.0, 10.0),
            at(1505.0, 390.0),
            at(-20.0, -10.0),
            at(-20.0, 410.0),
        ];
        let edges = [
            (1, 0, 1, false),
            (2, 2, 3, false),
            (3, 1, 4, true),
            (4, 4, 5, true),
            (5, 5, 2, true),
            (6, 6, 7, false),
        ];
        for (way, a, b, link) in edges {
            push_edge(&mut net, a, b, way, 0);
            net.edges.last_mut().unwrap().traversal_only = link;
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let ways: Vec<i64> = walk(&net, &mut search, at(0.0, 0.0), at(0.0, 400.0), &[])
            .expect("a walk on the track")
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        assert_eq!(ways, vec![6]);
    }

    /// A siding's stretch between the stops' tracks fits, the route from the nearest tracks keeps
    /// over the bound, and the route between two other tracks fits more cheaply than the stretch:
    /// the leg takes that route, where a fitting stretch kept the pairs from being tried (Grok 3 of
    /// the final reading of round 7).
    #[test]
    fn a_fitting_stretch_leaves_a_cheaper_pair_to_be_tried() {
        let east = |metres: f64| 4.0 + metres / (111_320.0 * 45f64.to_radians().cos());
        let at = |north: f64, along: f64| [45.0 + north / 110_540.0, east(along)];
        let mut net = Network::default();
        net.nodes = vec![
            at(0.0, 0.0),
            at(0.0, 550.0),
            at(0.0, 1100.0),
            at(200.0, 0.0),
            at(200.0, 450.0),
            at(200.0, 900.0),
            at(400.0, 0.0),
            at(400.0, 1000.0),
        ];
        for (way, a, b) in [(1, 0, 1), (1, 1, 2), (2, 3, 4), (2, 4, 5), (3, 6, 7)] {
            push_edge(&mut net, a, b, way, 0);
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let snap = |edge: usize, fraction: f64, distance: f64| Snap {
            edge,
            fraction,
            distance,
        };
        let starts = [snap(0, 0.0, 0.0), snap(2, 0.0, 150.0), snap(4, 0.05, 200.0)];
        let ends = [snap(1, 1.0, 0.0), snap(3, 1.0, 150.0), snap(4, 0.95, 200.0)];
        let (visits, _) = shortest_between(
            &net,
            &mut search,
            (&starts, &ends),
            &[[0.0, 0.0], [0.0, 1.0]],
            &|_| true,
            1000.0,
        )
        .expect("a route that fits");
        let ways: Vec<i64> = visits
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        assert!(ways.contains(&2) && !ways.contains(&3), "{ways:?}");
    }

    /// A double line whose second track has a vertex abreast of the stop: that track is one of
    /// the stop's tracks, where each of its two edges, the stop's foot at its end, was left out
    /// (review of 2026-12-05).
    #[test]
    fn a_track_passing_a_stop_at_a_vertex_is_one_of_its_tracks() {
        let mut net = Network::default();
        net.nodes = vec![
            [45.0, 3.99],
            [45.0, 4.01],
            [45.000045, 3.99],
            [45.000045, 4.0],
            [45.000045, 4.01],
        ];
        for (way, a, b) in [(1, 0, 1), (2, 2, 3), (2, 3, 4), (3, 0, 2), (4, 1, 4)] {
            push_edge(&mut net, a, b, way, 0);
            net.edges.last_mut().unwrap().corridor = "L".into();
        }
        net.index();
        let ways: Vec<i64> = snaps(&net, [44.99999, 4.0], &|_| true, false)
            .into_iter()
            .flat_map(|(_, tracks)| tracks)
            .map(|snap| net.edges[snap.edge].way)
            .collect();
        assert!(ways.contains(&2), "{ways:?}");
    }

    /// Three end tracks equally near the end of a leg the corridor fallback pairs: the same one is
    /// taken whatever the order of the network's rows, where the two kept for a component were
    /// the lowest edge indices (Sol 7 of the review of 2026-12-05).
    #[test]
    fn corridor_fallback_ends_are_taken_whatever_the_row_order() {
        let chosen = |order: [usize; 3]| {
            let mut net = Network::default();
            net.nodes = vec![
                [0.0, 0.0],
                [0.0, 0.005],
                [0.0001, 0.010],
                [0.0001, 0.0125],
                [0.0001, 0.015],
                [-0.0001, 0.010],
                [-0.0001, 0.015],
            ];
            push_edge(&mut net, 0, 1, 1, 0);
            let ends = [(2, 3, 2), (3, 4, 3), (5, 6, 4)];
            for index in order {
                let (a, b, way) = ends[index];
                push_edge(&mut net, a, b, way, 0);
            }
            push_edge(&mut net, 1, 2, 5, 0);
            push_edge(&mut net, 1, 5, 6, 0);
            net.index();
            let (_, end) = corridor_fallback_pair(&net, [0.0, 0.0025], [0.0, 0.0125], &|_| true)
                .expect("a pair");
            net.edges[end.edge].way
        };
        assert_eq!(chosen([0, 1, 2]), 2);
        assert_eq!(chosen([2, 1, 0]), 2);
    }

    /// A stop 22 m from its only track across the antimeridian finds it, where the cells either
    /// side of it never met (Sol 7 of the review of 2026-12-05).
    #[test]
    fn a_stop_across_the_antimeridian_finds_its_track() {
        let mut net = Network::default();
        net.nodes = vec![[-0.002, -179.9998], [0.002, -179.9998]];
        push_edge(&mut net, 0, 1, 1, 0);
        net.index();
        assert!(!snaps(&net, [0.0, 179.99999], &|_| true, false).is_empty());
    }

    /// Two routes nearly as short sharing nine edges of a trunk and the tail, each with its own
    /// branch of two edges, their middles 80 m apart: the leg keeps the trunk and not the middle of
    /// its branch, where the second route was dropped for the edges it shared and the branch was
    /// kept whole (Sol 4 of the review of 2026-12-05).
    #[test]
    fn a_second_route_sharing_most_edges_still_trims_its_branch() {
        let east = |metres: f64| metres / 111_320.0;
        let north = |metres: f64| metres / 110_540.0;
        let mut net = Network::default();
        net.nodes = (0..10)
            .map(|step| [0.0, east(500.0 * step as f64)])
            .collect();
        let junction = 9;
        net.nodes.extend([
            [north(40.0), east(4700.0)],
            [-north(40.0), east(4700.0)],
            [0.0, east(4900.0)],
            [0.0, east(5200.0)],
        ]);
        for step in 0..9 {
            push_edge(&mut net, step, step + 1, 1, 0);
        }
        for (way, middle) in [(2, 10), (3, 11)] {
            push_edge(&mut net, junction, middle, way, 0);
            push_edge(&mut net, middle, 12, way, 0);
        }
        push_edge(&mut net, 12, 13, 4, 0);
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            &net,
            &mut search,
            [-north(0.5), east(100.0)],
            [-north(0.5), east(5100.0)],
            &[],
        )
        .expect("a walk");
        let kept = |ways: &[i64]| -> f64 {
            visits
                .iter()
                .filter(|visit| ways.contains(&net.edges[visit.edge].way))
                .map(|visit| (visit.to - visit.from).abs() * net.edges[visit.edge].length)
                .sum()
        };
        assert!(kept(&[1]) > 4300.0, "{visits:?}");
        assert!(kept(&[2, 3]) < 300.0, "{visits:?}");
    }

    /// Two equal branches between two stops on the equator, inside the trip's drawn path: the
    /// train takes the same one whatever the order the network's rows were read in, where the
    /// search kept the branch it met first.
    #[test]
    fn equal_routes_are_taken_whatever_the_row_order() {
        let walked = |upper_first: bool| {
            let mut net = Network::default();
            net.nodes = vec![
                [0.0, 3.999],
                [0.0, 4.0],
                [0.001, 4.005],
                [-0.001, 4.005],
                [0.0, 4.01],
                [0.0, 4.011],
            ];
            push_edge(&mut net, 0, 1, 10, 0);
            let branches = if upper_first {
                [(21, 2), (22, 3)]
            } else {
                [(22, 3), (21, 2)]
            };
            for (way, middle) in branches {
                push_edge(&mut net, 1, middle, way, 0);
                push_edge(&mut net, middle, 4, way, 0);
            }
            push_edge(&mut net, 4, 5, 30, 0);
            net.index();
            let mut search = Search::new(net.nodes.len());
            let shape = [[0.0, 3.9995], [0.0, 4.0105]];
            walk(&net, &mut search, shape[0], shape[1], &shape)
                .expect("a route")
                .iter()
                .map(|visit| net.edges[visit.edge].way)
                .collect::<Vec<i64>>()
        };
        assert_eq!(walked(true), walked(false));
    }

    /// A track of the stop's line crossing it at 55 degrees within 10 m is not one of the stop's
    /// tracks: a line's tracks run within 20 degrees of each other.
    #[test]
    fn a_stop_offers_no_track_of_its_line_crossing_it() {
        let mut net = Network::default();
        net.nodes = vec![[45.0, 3.99], [45.0, 4.01], [44.995, 3.995], [45.005, 4.005]];
        push_edge(&mut net, 0, 1, 1, 0);
        push_edge(&mut net, 2, 3, 2, 0);
        push_edge(&mut net, 3, 1, 3, 0);
        net.index();
        let ways: Vec<i64> = snaps(&net, [45.00001, 4.0001], &|_| true, false)
            .iter()
            .flat_map(|(_, tracks)| tracks.iter().map(|snap| net.edges[snap.edge].way))
            .collect();
        assert_eq!(ways, [1], "{ways:?}");
    }

    /// Two lines side by side 5.6 m apart, the Frankston line bending north between two of its
    /// stations, the Pakenham line straight: the Frankston trains run on their own line, though
    /// the other line's track beside it is nearly as near the stations and 70 m shorter.
    #[test]
    fn a_leg_keeps_to_its_own_line_beside_another_lines_track() {
        let mut net = Network::default();
        net.nodes = vec![[44.99997, 3.999], [44.99997, 4.021]]; // 0, 1: junctions with both lines
        net.nodes.extend([
            [45.0, 4.0],     // 2-6: the Frankston line
            [45.0, 4.004],   //
            [45.0018, 4.01], //
            [45.0, 4.016],   //
            [45.0, 4.02],    //
        ]);
        net.nodes
            .extend([4.0, 4.004, 4.01, 4.016, 4.02].map(|longitude| [44.99995, longitude])); // 7-11
        for (way, line, nodes) in [
            (1, "Frankston Line", [0, 2, 3, 4, 5, 6, 1]),
            (2, "Pakenham Line", [0, 7, 8, 9, 10, 11, 1]),
        ] {
            for pair in nodes.windows(2) {
                push_edge(&mut net, pair[0], pair[1], way, 0);
                net.edges.last_mut().unwrap().corridor = line.into();
            }
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(&net, &mut search, [45.00001, 4.002], [45.00001, 4.018], &[])
            .expect("a walk along the Frankston line");
        assert!(visits.iter().all(|visit| net.edges[visit.edge].way == 1));
    }

    /// Two tracks from a junction to another 1.6 km on, track A on the parallel 45 and track B
    /// `apart` degrees north of it, each in pieces of `piece` degrees and with its own ref (A's
    /// connectors ways 10 and 15 and pieces way 11, B's 20, 25 and 21); beyond them two
    /// approaches 4.4 km apart reach the next station.
    fn two_lines_then_two_approaches(apart: f64, piece: f64, refs: [&str; 2]) -> Network {
        let mut net = Network::default();
        net.nodes = vec![
            [45.0, 3.999],   // 0: the junction before the line
            [45.0, 4.021],   // 1: the junction after the line
            [45.02, 4.026],  // 2: the northern approach
            [44.98, 4.0262], // 3: the southern approach, a little longer
            [45.0, 4.031],   // 4: the station's throat
            [45.0, 4.032],   // 5: the station
        ];
        let steps = (0.02 / piece).round() as usize;
        for (latitude, way, reference) in [(45.0, 11, refs[0]), (45.0 + apart, 21, refs[1])] {
            let first = net.nodes.len();
            net.nodes
                .extend((0..=steps).map(|step| [latitude, 4.0 + piece * step as f64]));
            let edges = net.edges.len();
            push_edge(&mut net, 0, first, way - 1, 0);
            for node in first..first + steps {
                push_edge(&mut net, node, node + 1, way, 0);
            }
            push_edge(&mut net, first + steps, 1, way + 4, 0);
            for edge in &mut net.edges[edges..] {
                edge.corridor = reference.into();
            }
        }
        for (way, a, b) in [(31, 1, 2), (32, 2, 4), (41, 1, 3), (42, 3, 4), (50, 4, 5)] {
            push_edge(&mut net, a, b, way, 0);
        }
        net.index();
        net
    }

    /// The ways a walk between the two stations of `two_lines_then_two_approaches` keeps, each
    /// once in walking order.
    fn kept_ways(net: &Network) -> Vec<i64> {
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            net,
            &mut search,
            [44.99999, 3.9995],
            [45.00001, 4.0315],
            &[],
        )
        .unwrap_or_default();
        let mut ways: Vec<i64> = visits
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        ways.dedup();
        ways
    }

    /// A double-track line whose trains then reach the next station by one of two approaches
    /// 4.4 km apart: the train runs on the line whichever approach it takes, so the leg keeps the
    /// line and leaves out only the approaches, where its way is unknown.
    #[test]
    fn an_ambiguous_leg_keeps_the_line_both_routes_run_on() {
        let net = two_lines_then_two_approaches(0.00005, 0.005, ["main", "main"]);
        assert_eq!(kept_ways(&net), [10, 11, 15, 50]);
    }

    /// The same line with its tracks 20 m apart, each mapped in edges of 20 m: the two routes run
    /// on its tracks together, though no two of their edges run beside each other for 30 m, where
    /// a 30 m minimum for each pair of edges kept none of it (review of 2026-12-04).
    #[test]
    fn an_ambiguous_leg_keeps_a_line_mapped_in_short_edges() {
        let net = two_lines_then_two_approaches(0.00018, 0.000254, ["main", "main"]);
        assert_eq!(kept_ways(&net), [10, 11, 15, 50]);
    }

    /// Two lines of different refs, and a line's two unnamed tracks, 20 m apart for 1.6 km: either
    /// way the routes run together within 50 m, which makes nearly the same noise whichever track
    /// carries the train, so the leg keeps the stretch, where keeping only one line's tracks took
    /// the trains off both (4.7 % of India's ambiguous legs' train-km and 9.9 % of Europe's; the
    /// coordinator's decision of 2026-12-04).
    #[test]
    fn an_ambiguous_leg_keeps_tracks_running_together_whatever_their_lines() {
        for refs in [["A", "B"], ["", ""]] {
            let net = two_lines_then_two_approaches(0.00018, 0.005, refs);
            assert_eq!(kept_ways(&net), [10, 11, 15, 50], "{refs:?}");
        }
    }

    /// A second route 20 m beside the line for 6.3 km, then 300 m off beside its last 390 m: the
    /// leg keeps the line where the two run together and leaves out its last piece, where the
    /// routes passed a median test of nearness and the whole line was kept (review of 2026-12-04).
    #[test]
    fn an_ambiguous_leg_keeps_only_where_its_routes_run_together() {
        let mut net = Network::default();
        net.nodes = vec![[45.0, 3.999], [45.0, 4.086], [45.0, 4.087]]; // the junctions, the station
        let first = net.nodes.len();
        net.nodes
            .extend((0..=17).map(|step| [45.0, 4.0 + 0.005 * f64::from(step)])); // the line
        push_edge(&mut net, 0, first, 10, 0);
        for step in 0..17 {
            let way = if step == 16 { 19 } else { 11 };
            push_edge(&mut net, first + step, first + step + 1, way, 0);
        }
        push_edge(&mut net, first + 17, 1, 15, 0);
        let other = net.nodes.len();
        net.nodes
            .extend((0..=16).map(|step| [45.00018, 4.0 + 0.005 * f64::from(step)]));
        net.nodes
            .extend([[45.0027, 4.08], [45.0027, 4.085], [45.00018, 4.085]]);
        push_edge(&mut net, 0, other, 20, 0);
        for node in other..other + 19 {
            push_edge(&mut net, node, node + 1, 21, 0);
        }
        push_edge(&mut net, other + 19, 1, 25, 0);
        push_edge(&mut net, 1, 2, 50, 0);
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            &net,
            &mut search,
            [44.99999, 3.9995],
            [45.00001, 4.0865],
            &[],
        )
        .expect("the line where the routes run together");
        let kept = |way: i64| -> f64 {
            visits
                .iter()
                .filter(|visit| net.edges[visit.edge].way == way)
                .map(|visit| (visit.to - visit.from).abs() * net.edges[visit.edge].length)
                .sum()
        };
        // Of the last piece only the few metres where the second route's junction runs beside it.
        assert!(
            kept(11) > 6000.0 && kept(19) < 10.0,
            "{} {}",
            kept(11),
            kept(19)
        );
    }

    /// Two mirrored routes between two stations whose middle edges cross in an X at 51 degrees:
    /// the train takes one or the other, so neither middle edge is its, where an edge whose middle
    /// lay within 50 m of the other route was kept whole.
    #[test]
    fn an_ambiguous_leg_keeps_no_edge_that_only_crosses_the_other_route() {
        let mut net = Network::default();
        net.nodes = vec![
            [45.0, 3.999],   // 0: the first station's track
            [45.0, 4.0],     // 1: where the routes part
            [45.003, 4.008], // 2
            [44.997, 4.012], // 3
            [44.997, 4.008], // 4
            [45.003, 4.012], // 5
            [45.0, 4.02],    // 6: where they meet
            [45.0, 4.021],   // 7: the second station's track
        ];
        for (way, a, b) in [
            (1, 0, 1),
            (2, 1, 2),
            (3, 2, 3),
            (4, 3, 6),
            (5, 1, 4),
            (6, 4, 5),
            (7, 5, 6),
            (8, 6, 7),
        ] {
            push_edge(&mut net, a, b, way, 0);
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            &net,
            &mut search,
            [44.99999, 3.9995],
            [44.99999, 4.0205],
            &[],
        )
        .expect("the stations' tracks");
        let ways: Vec<i64> = visits
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        assert_eq!(ways, [1, 8]);
    }

    /// A leg 10 km long whose two near-equal routes share a 19.7 km trunk and part over the last
    /// 11 km: the leg keeps the trunk, within its 27 km bound, though either whole route passes
    /// the bound, where the tail one route alone takes refused the trunk with it.
    #[test]
    fn a_tail_one_route_alone_takes_does_not_refuse_the_trunk_both_share() {
        let mut net = Network::default();
        net.nodes = vec![
            [0.0, -0.009], // 0: the first station's track
            [0.0, 0.0],    // 1: the trunk's start
            [0.05, 0.17],  // 2: the trunk's end, where the routes part
            [0.015, 0.14], // 3: the first route's tail
            [0.012, 0.11], // 4
            [0.04, 0.13],  // 5: the second route's tail
            [0.02, 0.10],  // 6
            [0.0, 0.0898], // 7: where they meet
            [0.0, 0.0988], // 8: the second station's track
        ];
        for (way, a, b) in [
            (1, 0, 1),
            (2, 1, 2),
            (3, 2, 3),
            (4, 3, 4),
            (5, 4, 7),
            (6, 2, 5),
            (7, 5, 6),
            (8, 6, 7),
            (9, 7, 8),
        ] {
            push_edge(&mut net, a, b, way, 0);
        }
        net.index();
        let mut search = Search::new(net.nodes.len());
        let visits = walk(
            &net,
            &mut search,
            [0.00001, -0.0005],
            [0.00001, 0.0903],
            &[],
        )
        .expect("the trunk both routes share");
        let ways: Vec<i64> = visits
            .iter()
            .map(|visit| net.edges[visit.edge].way)
            .collect();
        assert_eq!(ways, [1, 2, 9]);
    }

    #[test]
    fn corridor_fallback_connects_parallel_tracks_with_distant_crossover_and_isolated_families() {
        // Two parallel heavy-rail tracks 10 m apart running east from x=0 to x=0.02 (~2.2 km),
        // split into three segments each so the start and end edges share no node and force
        // neighbour expansion, and linked only by a crossover at x=-0.005 (550 m west, outside
        // the 250 m leg corridor). A family-0 stub sits closer to `from` and must not poison
        // family-1 traversal.
        let mut net = Network::default();
        net.nodes = vec![
            [0.0, -0.005],      // 0: west crossover north
            [0.0001, -0.005],   // 1: west crossover south
            [0.0, 0.0],         // 2: track 1 start
            [0.0, 0.007],       // 3: track 1 mid-1
            [0.0, 0.014],       // 4: track 1 mid-2
            [0.0, 0.02],        // 5: track 1 end
            [0.0001, 0.0],      // 6: track 2 start
            [0.0001, 0.007],    // 7: track 2 mid-1
            [0.0001, 0.014],    // 8: track 2 mid-2
            [0.0001, 0.02],     // 9: track 2 end
            [-0.00001, 0.0],    // 10: family-0 stub start
            [-0.00001, 0.0005], // 11: family-0 stub end
        ];
        push_edge(&mut net, 0, 1, 1, 0);
        push_edge(&mut net, 0, 2, 2, 0);
        push_edge(&mut net, 1, 6, 3, 0);
        push_edge(&mut net, 2, 3, 10, 0); // Track 1 west
        push_edge(&mut net, 3, 4, 11, 0); // Track 1 mid
        push_edge(&mut net, 4, 5, 12, 0); // Track 1 east
        push_edge(&mut net, 6, 7, 20, 0); // Track 2 west
        push_edge(&mut net, 7, 8, 21, 0); // Track 2 mid
        push_edge(&mut net, 8, 9, 22, 0); // Track 2 east
        push_edge(&mut net, 10, 11, 30, 5); // family 0 stub
        net.index();

        // Start pin sits 2 m south of Track 1 (and 1 m from family-0 stub); end pin sits 2 m
        // north of Track 2. Primary single-snap lands on Track 1 -> Track 2 (disconnected inside
        // the 250 m corridor), while corridor_fallback_pair traverses Track 1 or Track 2.
        let from = [0.00002, 0.0];
        let to = [0.00008, 0.02];
        let shape = [[0.00005, 0.0], [0.00005, 0.02]];
        let mut search = Search::new(net.nodes.len());
        let visits = walk(&net, &mut search, from, to, &shape).expect("parallel track fallback");
        assert_eq!(visits.len(), 3);
        let ways: Vec<i64> = visits.iter().map(|v| net.edges[v.edge].way).collect();
        assert!(
            ways == [10, 11, 12] || ways == [20, 21, 22],
            "ways={ways:?}"
        );
        // Closest start sharing the only end's edge at equal fraction must not block a second
        // start in the same component from pairing with that end.
        let mut net2 = Network::default();
        net2.nodes = vec![[0.0, 0.0], [0.005, 0.0], [0.0025, 0.0005]];
        push_edge(&mut net2, 0, 1, 40, 0);
        push_edge(&mut net2, 1, 2, 41, 0);
        net2.index();
        let pair = corridor_fallback_pair(&net2, [0.0025, 0.0002], [0.0025, -0.0025], &|_| true)
            .expect("second start in same component");
        assert_eq!(
            (net2.edges[pair.0.edge].way, net2.edges[pair.1.edge].way),
            (41, 40)
        );
    }
}
