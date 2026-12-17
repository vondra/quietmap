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
            crate::geometry::wrapped_longitude_delta(p[1], q[1]) * p[0].to_radians().cos(),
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
#[path = "route_tests.rs"]
mod tests;
