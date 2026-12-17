//! Match normalized observations through one topology and emit category claims on original way intervals.
use super::{
    leg_matcher::LegMatcher,
    model::RailModel,
    movements::{self, Location, Movement, Record},
    network::Network,
    parallel_tracks::{carries_freight, carries_passengers},
    service,
    source_routes::Routes,
    square_intervals::Interval,
    twin_tracks::{TwinStretch, TwinTracks},
    types::Crossing,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

pub type Claims = HashMap<[u16; 2], Vec<(Interval, i64)>>;
/// A claim's share of its observation's trains of one kind (`Interval::shared_passengers`).
type SharedClaim = fn(Interval, f64) -> Interval;

pub struct MatchedInputs {
    pub claims: Claims,
    pub crossings: HashMap<[u16; 2], Vec<Crossing>>,
}

pub(super) fn interval(
    movement: &Movement,
    way: i64,
    segment: i16,
    from: f64,
    to: f64,
    matching: u8,
) -> Interval {
    Interval {
        osm_id: way,
        segment_idx: segment,
        from_m: from.min(to),
        to_m: from.max(to),
        country: movement.country.as_bytes().try_into().unwrap(),
        source_id: movement.source_id,
        passenger: movement.passenger.unwrap_or(0.0) + movement.missing_calendar_estimate[0],
        freight: movement.freight.unwrap_or(0.0) + movement.missing_calendar_estimate[1],
        passenger_status: movement.passenger_status,
        freight_status: movement.freight_status,
        matching,
        missing_calendar_estimate: movement.missing_calendar_estimate,
        stop: 0,
        resolved_section: None,
    }
}

/// The tracks yard polygons take for their own (`yards`), and the squares already read for them.
type YardTracks = (HashSet<super::yards::YardEdgeKey>, HashSet<[u16; 2]>);

/// A scope's network with the tracks yard polygons take for their own (`Network::yard_edges`),
/// each square's yards read once across the scopes.
fn network_with_yards(
    geography: &Path,
    bounds: [f64; 4],
    (yard_tracks, read_squares): &mut YardTracks,
) -> Result<Network, String> {
    let mut graph = Network::read(geography, bounds)?;
    let unread: HashSet<[u16; 2]> = graph
        .edges
        .iter()
        .map(|edge| edge.square)
        .filter(|square| !read_squares.contains(square))
        .collect();
    yard_tracks.extend(super::yards::yard_stamped_keys(
        geography,
        &unread,
        &HashSet::new(),
    )?);
    read_squares.extend(unread);
    graph.yard_edges = (0..graph.edges.len())
        .filter(|&index| {
            let edge = &graph.edges[index];
            yard_tracks.contains(&(edge.square, edge.way, edge.segment))
        })
        .collect();
    Ok(graph)
}

fn expand_halo(squares: &HashSet<[u16; 2]>) -> HashSet<[u16; 2]> {
    let mut expanded = HashSet::with_capacity(squares.len());
    for &[x, y] in squares {
        for dx in -1i32..=1 {
            for dy in -1i32..=1 {
                let (nx, ny) = (i32::from(x) + dx, i32::from(y) + dy);
                if (0..512).contains(&nx) && (0..512).contains(&ny) {
                    expanded.insert([nx as u16, ny as u16]);
                }
            }
        }
    }
    expanded
}

fn bounds_squares(bounds: [f64; 4]) -> [u16; 4] {
    let nw = crate::geometry::square_of(bounds[2], bounds[1]);
    let se = crate::geometry::square_of(bounds[0], bounds[3]);
    [nw.x, se.x, nw.y, se.y]
}

fn intersects(bounds: [f64; 4], squares: &HashSet<[u16; 2]>) -> bool {
    let [x0, x1, y0, y1] = bounds_squares(bounds);
    squares
        .iter()
        .any(|square| (x0..=x1).contains(&square[0]) && (y0..=y1).contains(&square[1]))
}

struct CollectedRecords {
    groups: BTreeMap<(u16, String), Vec<Movement>>,
    crossing_groups: BTreeMap<u16, Vec<Crossing>>,
    claims: Claims,
    crossings: HashMap<[u16; 2], Vec<Crossing>>,
    interval_keys: Vec<super::yards::YardEdgeKey>,
    unlocated: (usize, f64, f64),
    incomplete_zeros: usize,
}

fn collect_records(
    model: &RailModel,
    flows: &Path,
    start: &str,
    end: &str,
    halo_squares: &HashSet<[u16; 2]>,
) -> Result<CollectedRecords, String> {
    let mut collected = CollectedRecords {
        groups: BTreeMap::new(),
        crossing_groups: BTreeMap::new(),
        claims: HashMap::new(),
        crossings: HashMap::new(),
        interval_keys: Vec::new(),
        unlocated: (0, 0.0, 0.0),
        incomplete_zeros: 0,
    };
    movements::read(flows, start, end, |record| {
        match record {
            Record::Movement(movement) => {
                let mut movement = *movement;
                if model.source(movement.source_id).is_none() {
                    return Err(format!(
                        "unknown rail movement source {}",
                        movement.source_id
                    ));
                }
                if matches!(movement.location, Location::Unlocated { .. }) {
                    collected.unlocated.0 += 1;
                    collected.unlocated.1 +=
                        movement.passenger.unwrap_or(0.0) + movement.freight.unwrap_or(0.0);
                    collected.unlocated.2 += movement.missing_calendar_estimate.iter().sum::<f64>();
                    return Ok(());
                }
                if !movement.retain_categories_with_annual_evidence() {
                    collected.incomplete_zeros += 1;
                    return Ok(());
                }
                if let Location::Interval {
                    square,
                    way,
                    segment,
                    from_m,
                    to_m,
                    occurrence,
                } = movement.location
                {
                    collected.interval_keys.push((square, way, segment));
                    if halo_squares.contains(&square) {
                        collected.claims.entry(square).or_default().push((
                            interval(&movement, way, segment, from_m, to_m, movement.matching),
                            occurrence,
                        ));
                    }
                } else {
                    collected
                        .groups
                        .entry((movement.source_id, movement.country.clone()))
                        .or_default()
                        .push(movement);
                }
            }
            Record::Crossing(crossing) => {
                if model.source(crossing.source_id).is_none() {
                    return Err(format!(
                        "unknown rail crossing source {}",
                        crossing.source_id
                    ));
                }
                if crossing.soundings.iter().any(|&soundings| soundings > 0.0) {
                    let square = crate::geometry::square_of(crossing.lat, crossing.lon);
                    collected
                        .crossings
                        .entry([square.x, square.y])
                        .or_default()
                        .push(crossing.clone());
                }
                if crossing.total_periods.is_some() {
                    collected
                        .crossing_groups
                        .entry(crossing.source_id)
                        .or_default()
                        .push(crossing);
                }
            }
            Record::Window { .. } => unreachable!(),
        }
        Ok(())
    })?;
    Ok(collected)
}

fn in_yard_bounds(yard_bounds: &[[u16; 4]], square: [u16; 2]) -> bool {
    yard_bounds
        .iter()
        .any(|b| square[0] >= b[0] && square[0] <= b[1] && square[1] >= b[2] && square[1] <= b[3])
}

#[allow(clippy::too_many_arguments)]
fn match_scope_services(
    scope: &str,
    movements: &[Movement],
    routes: &Routes,
    geography: &Path,
    bounds: [f64; 4],
    yards: &mut YardTracks,
    claim_squares: &HashSet<[u16; 2]>,
    yard_bounds: &[[u16; 4]],
    yard_direct_claims: &mut HashSet<super::yards::YardEdgeKey>,
    claims: &mut Claims,
) -> Result<(), String> {
    let services = movements
        .iter()
        .filter(|movement| matches!(movement.location, Location::Service { .. }));
    if services.clone().next().is_none() {
        return Ok(());
    }
    let graph = network_with_yards(geography, bounds, yards)?;
    let mut matcher = LegMatcher::new(&graph);
    let mut twins = TwinTracks::new(&graph, carries_passengers);
    let mut occurrence = 0;
    let mut totals = [0; 4];
    for (index, movement) in services.enumerate() {
        let Location::Service { stops, shape } = &movement.location else {
            unreachable!()
        };
        let matched = service::match_service(routes, &mut matcher, &mut twins, stops, shape);
        totals[usize::from(matched.matching)] += 1;
        totals[3] += matched.failed;
        let offset = occurrence;
        for passage in matched.passages {
            occurrence = occurrence.max(offset + passage.occurrence + 1);
            if in_yard_bounds(yard_bounds, passage.square) {
                yard_direct_claims.insert((passage.square, passage.way, passage.segment));
            }
            if claim_squares.contains(&passage.square) {
                claims.entry(passage.square).or_default().push((
                    interval(
                        movement,
                        passage.way,
                        passage.segment,
                        passage.from,
                        passage.to,
                        matched.matching,
                    )
                    .shared_passengers(passage.share),
                    offset + passage.occurrence,
                ));
            }
        }
        if index % 1000 == 0 {
            eprintln!(
                "railways: {scope}: {index} patterns, {} claims",
                claims.values().map(Vec::len).sum::<usize>()
            );
        }
    }
    matcher.report();
    eprintln!(
        "railways: {scope}: {} relation, {} graph, {} failed legs",
        totals[1], totals[2], totals[3]
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn match_scope_station_pairs(
    model: &RailModel,
    scope: &str,
    movements: &[Movement],
    geography: &Path,
    bounds: [f64; 4],
    yards: &mut YardTracks,
    claim_squares: &HashSet<[u16; 2]>,
    yard_bounds: &[[u16; 4]],
    yard_direct_claims: &mut HashSet<super::yards::YardEdgeKey>,
    claims: &mut Claims,
) -> Result<(), String> {
    let Some(template) = movements
        .iter()
        .find(|movement| matches!(movement.location, Location::StationPair { .. }))
    else {
        return Ok(());
    };
    let graph = network_with_yards(geography, bounds, yards)?;
    let pairs = super::station_pairs::match_pairs(&graph, movements);
    let mut passenger_twins = TwinTracks::new(&graph, carries_passengers);
    let mut freight_twins = TwinTracks::new(&graph, carries_freight);
    // A fallback-vintage timetable cannot prove absence of service on unmatched target-year tracks.
    let fallback = movements
        .iter()
        .any(|movement| movement.attributes.contains_key("fallback_vintage"));
    for (index, edge) in graph.edges.iter().enumerate() {
        if edge.traversal_only {
            continue;
        }
        let observed = pairs.edges.get(&index);
        let residual = (!fallback)
            .then(|| model.residuals.get(scope))
            .flatten()
            .filter(|_| !pairs.quarantine.contains(&index));
        if observed.is_none() && residual.is_none() {
            continue;
        }
        if let Some(observed) = observed {
            // A station pair's trains, walked on one track, are shared over its line's tracks like
            // a timetable's passage: passenger trains over passenger tracks, freight over freight.
            if in_yard_bounds(yard_bounds, edge.square) {
                yard_direct_claims.insert((edge.square, edge.way, edge.segment));
            }
            for (movement, kept) in observed {
                let kinds: [(&mut TwinTracks, SharedClaim); 2] = [
                    (&mut passenger_twins, Interval::shared_passengers),
                    (&mut freight_twins, Interval::shared_freight),
                ];
                for (twins, shared) in kinds {
                    for piece in twins.share(index, kept[0], kept[1]) {
                        let walked = piece.walked.then_some(TwinStretch {
                            edge: index,
                            from: piece.from,
                            to: piece.to,
                        });
                        for stretch in walked.into_iter().chain(piece.twins) {
                            let track = &graph.edges[stretch.edge];
                            let at = |fraction: f64| {
                                track.extent[0] + fraction * (track.extent[1] - track.extent[0])
                            };
                            if in_yard_bounds(yard_bounds, track.square) {
                                yard_direct_claims.insert((track.square, track.way, track.segment));
                            }
                            if claim_squares.contains(&track.square) {
                                let claim = interval(
                                    movement,
                                    track.way,
                                    track.segment,
                                    at(stretch.from),
                                    at(stretch.to),
                                    2,
                                );
                                claims
                                    .entry(track.square)
                                    .or_default()
                                    .push((shared(claim, piece.share), 0));
                            }
                        }
                    }
                }
            }
            continue;
        }
        if in_yard_bounds(yard_bounds, edge.square) {
            yard_direct_claims.insert((edge.square, edge.way, edge.segment));
        }
        if !claim_squares.contains(&edge.square) {
            continue;
        }
        let residual = residual.unwrap();
        let mut row = template.clone();
        row.source_id = residual.source_id;
        row.passenger = Some(residual.passenger);
        row.freight = Some(residual.freight);
        row.passenger_status = 2;
        row.freight_status = 2;
        row.coverage = Default::default();
        row.estimate_missing_calendar();
        claims.entry(edge.square).or_default().push((
            interval(
                &row,
                edge.way,
                edge.segment,
                edge.extent[0],
                edge.extent[1],
                0,
            ),
            0,
        ));
    }
    Ok(())
}

fn match_crossing_groups(
    model: &RailModel,
    geography: &Path,
    squares: &HashSet<[u16; 2]>,
    crossing_groups: BTreeMap<u16, Vec<Crossing>>,
    yard_direct_claims: &HashSet<super::yards::YardEdgeKey>,
    claims: &mut Claims,
) -> Result<(), String> {
    for (source_id, crossings) in crossing_groups {
        let source = model
            .source(source_id)
            .ok_or_else(|| format!("unknown rail crossing source {source_id}"))?;
        let country: [u8; 2] = source
            .owner
            .as_bytes()
            .try_into()
            .map_err(|_| format!("rail crossing source {source_id} lacks a 2-letter owner"))?;
        let scope = format!("{source_id}:{}", source.owner);
        let bounds = *model
            .network_bounds
            .get(&scope)
            .ok_or_else(|| format!("rail model lacks network bounds for {scope}"))?;
        if !intersects(bounds, squares) {
            continue;
        }
        eprintln!(
            "railways: match {scope}: {} flow crossings",
            crossings.len()
        );
        let graph = Network::read(geography, bounds)?;
        let graph_squares: HashSet<[u16; 2]> = graph
            .edges
            .iter()
            .filter(|edge| !edge.traversal_only && edge.rail_type == 0 && edge.country == country)
            .map(|edge| edge.square)
            .collect();
        let yard_keys =
            super::yards::yard_stamped_keys(geography, &graph_squares, yard_direct_claims)?;
        for (square, claim) in super::crossings::match_crossings(
            model, &graph, &crossings, source_id, country, squares, claims, &yard_keys,
        ) {
            claims.entry(square).or_default().push((claim, 0));
        }
    }
    Ok(())
}

pub fn read(
    model: &RailModel,
    geography: &Path,
    flows: &Path,
    start: &str,
    end: &str,
    squares: &HashSet<[u16; 2]>,
) -> Result<MatchedInputs, String> {
    let halo_squares = expand_halo(squares);
    let CollectedRecords {
        groups,
        crossing_groups,
        mut claims,
        crossings,
        interval_keys,
        unlocated,
        incomplete_zeros,
    } = collect_records(model, flows, start, end, &halo_squares)?;
    // When crossing inventories allocate across global cross-sections, keep 1-ring neighbour
    // timetable claims so boundary tracks see their parallel sibling's timetable across cuts,
    // and track direct-claim keys across the full crossing graph bounds for yard exemptions.
    let claim_squares = if crossing_groups.is_empty() {
        squares
    } else {
        &halo_squares
    };
    let mut yard_bounds: Vec<[u16; 4]> = Vec::new();
    for &source_id in crossing_groups.keys() {
        let source = model
            .source(source_id)
            .ok_or_else(|| format!("unknown rail crossing source {source_id}"))?;
        let scope = format!("{source_id}:{}", source.owner);
        if let Some(&bounds) = model.network_bounds.get(&scope)
            && intersects(bounds, squares)
        {
            yard_bounds.push(bounds_squares(bounds));
        }
    }
    let mut yard_direct_claims: HashSet<super::yards::YardEdgeKey> = interval_keys
        .into_iter()
        .filter(|&(sq, _, _)| in_yard_bounds(&yard_bounds, sq))
        .collect();
    if unlocated.0 > 0 {
        eprintln!(
            "railways: {} unlocated observations: {} observed and {} calendar-estimated daily departures remain spatially unknown",
            unlocated.0, unlocated.1, unlocated.2
        );
    }
    eprintln!(
        "railways: {incomplete_zeros} zero-only partial-calendar observations retain modelled traffic"
    );
    let routes = if groups
        .values()
        .flatten()
        .any(|movement| matches!(movement.location, Location::Service { .. }))
    {
        Some(Routes::read(geography)?)
    } else {
        None
    };
    let mut yards: YardTracks = Default::default();
    let rail_squares = if groups
        .values()
        .flatten()
        .any(super::local_match::observed_locally)
    {
        super::local_match::rail_squares(geography, claim_squares)?
    } else {
        Vec::new()
    };
    let mut stops = 0;
    for ((source, country), movements) in groups {
        let scope = format!("{source}:{country}");
        let bounds = *model
            .network_bounds
            .get(&scope)
            .ok_or_else(|| format!("rail model lacks network bounds for {scope}"))?;
        if !intersects(bounds, claim_squares) {
            continue;
        }
        eprintln!("railways: match {scope}: {} observations", movements.len());
        if let Some(routes) = routes.as_ref() {
            match_scope_services(
                &scope,
                &movements,
                routes,
                geography,
                bounds,
                &mut yards,
                claim_squares,
                &yard_bounds,
                &mut yard_direct_claims,
                &mut claims,
            )?;
        }
        match_scope_station_pairs(
            model,
            &scope,
            &movements,
            geography,
            bounds,
            &mut yards,
            claim_squares,
            &yard_bounds,
            &mut yard_direct_claims,
            &mut claims,
        )?;
        stops = super::local_match::apply(
            model,
            geography,
            &movements,
            &rail_squares,
            &mut claims,
            stops,
        )?;
    }
    if !yard_bounds.is_empty() {
        for (&square, list) in &claims {
            if in_yard_bounds(&yard_bounds, square) {
                for (iv, _) in list {
                    if iv.resolved_section.is_none() {
                        yard_direct_claims.insert((square, iv.osm_id, iv.segment_idx));
                    }
                }
            }
        }
    }
    match_crossing_groups(
        model,
        geography,
        squares,
        crossing_groups,
        &yard_direct_claims,
        &mut claims,
    )?;
    claims.retain(|square, _| squares.contains(square));
    Ok(MatchedInputs { claims, crossings })
}
