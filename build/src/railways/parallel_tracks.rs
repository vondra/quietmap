//! Allocate category evidence once per corridor and share it among its tracks.
use super::cross_sections::{LineSegment, cross_sections};
use super::encode::{Expanded, MATCHING_SHARED_BY_TRACKS};
use super::merge::{CategoryFlow, RowTraffic, STATUS_ESTIMATED, STATUS_KNOWN, STATUS_UNKNOWN};
use super::model::RailModel;
use super::parallel_geometry::{LineTags, project_tracks};
use tiles::sources::GUESSED_TRAIN_SOURCES;

pub(super) fn scope_winner(
    model: &RailModel,
    own_iso: [u8; 2],
    members: &[usize],
    flows: &[RowTraffic],
    line_ranked: bool,
    category: fn(&RowTraffic) -> CategoryFlow,
) -> u16 {
    let mut winner = 0u16;
    for &member in members {
        let flow = category(&flows[member]);
        if flow.status == STATUS_UNKNOWN
            || !model.source_applies_to_row(flow.source_id, own_iso)
            || (line_ranked && model.is_residual(flow.source_id))
        {
            continue;
        }
        if winner != 0 && model.blocks_foreign_national(winner, flow.source_id) {
            continue;
        }
        if model.should_overwrite(winner, flow.source_id) {
            winner = flow.source_id;
        }
    }
    winner
}

pub(super) fn scope_value(
    model: &RailModel,
    members: &[usize],
    flows: &[RowTraffic],
    winner: u16,
    category: fn(&RowTraffic) -> CategoryFlow,
) -> CategoryFlow {
    // A stop's departures stamp every track near it (`local_match`): the line carries each stop's
    // once, both directions where they share one, each direction's where its platform is its own
    // stop. Summed once a track, a line counted every train once a track (Stockholm's Alvik, three
    // lines at 1,430 a track each, audit 2026-11-12; New York's three-track lines three times).
    let mut stops = std::collections::HashSet::new();
    let carriers: Vec<CategoryFlow> = members
        .iter()
        .map(|&member| category(&flows[member]))
        .filter(|flow| flow.status != STATUS_UNKNOWN && flow.source_id == winner)
        .filter(|flow| flow.stop == 0 || stops.insert(flow.stop))
        .collect();
    let divisor = if model.stamps_whole_line(winner) {
        carriers.len() as f64
    } else {
        1.0
    };
    let mut periods = [0.0; 3];
    let mut missing_calendar_estimate = [0.0; 3];
    for flow in &carriers {
        for (total, value) in periods.iter_mut().zip(flow.periods) {
            *total += value / divisor;
        }
        for (total, value) in missing_calendar_estimate
            .iter_mut()
            .zip(flow.missing_calendar_estimate)
        {
            *total += value / divisor;
        }
    }
    CategoryFlow {
        periods,
        missing_calendar_estimate,
        status: if carriers.iter().any(|flow| flow.status == STATUS_KNOWN) {
            STATUS_KNOWN
        } else {
            STATUS_ESTIMATED
        },
        source_id: winner,
        matching: carriers.iter().fold(0, |mask, flow| mask | flow.matching),
        stop: 0,
    }
}

fn daily_total(flow: &CategoryFlow) -> f64 {
    flow.periods.iter().sum()
}

pub(super) fn carries_passengers(mode: u8) -> bool {
    mode != 2
}

pub(super) fn carries_freight(mode: u8) -> bool {
    mode != 1
}

struct TrackEvidence<'a> {
    model: &'a RailModel,
    domestic: &'a [RowTraffic],
    foreign: &'a [RowTraffic],
    priors: &'a [RowTraffic],
}

fn track_share(
    evidence: &TrackEvidence<'_>,
    own_iso: [u8; 2],
    members: &[usize],
    category: fn(&RowTraffic) -> CategoryFlow,
    own: usize,
    is_freight: bool,
    allows: impl Fn(usize) -> bool,
) -> CategoryFlow {
    let TrackEvidence {
        model,
        domestic,
        foreign,
        priors,
    } = *evidence;
    // Ranked evidence from either timetable marks the line active; a no-service stamp beside
    // it is a walk gap on that piece, not silence.
    let line_ranked = members.iter().any(|&member| {
        [
            domestic[member].passenger,
            domestic[member].freight,
            foreign[member].passenger,
            foreign[member].freight,
        ]
        .iter()
        .any(|flow| flow.status != STATUS_UNKNOWN && !model.is_residual(flow.source_id))
    });
    // Each ranked source counts over the tracks whose claims it holds (the merge leaves a track
    // both claim to the higher rank, so no train counts twice on one track), conserved there; the
    // section's winner over the rest. Shared over every track of the section, a higher-ranked
    // source on one track left a whole line's count at zero beside it (Mumbai's Central Line, 7.8
    // km at no train beside 20.7 trains of a long-distance timetable on an untagged track; 32.6 km
    // of tagged tracks open to passengers outside Europe, India 30.3; the final reading of round
    // 7).
    let ranked = |member: usize| {
        let flow = category(&domestic[member]);
        (flow.status != STATUS_UNKNOWN
            && model.source_applies_to_row(flow.source_id, own_iso)
            && !(line_ranked && model.is_residual(flow.source_id)))
        .then_some(flow.source_id)
    };
    let winner = scope_winner(model, own_iso, members, domestic, line_ranked, category);
    let holder = ranked(own).filter(|&source| winner != 0 && source != winner);
    let members: Vec<usize> = members
        .iter()
        .copied()
        .filter(|&member| match holder {
            Some(source) => ranked(member) == Some(source),
            None => ranked(member).is_none_or(|source| source == winner),
        })
        .collect();
    let members = members.as_slice();
    let tracks = members.len() as f64;
    let mut capable_count = 0usize;
    let mut prior = CategoryFlow::default();
    for &member in members {
        if !allows(member) {
            continue;
        }
        capable_count += 1;
        let flow = category(&priors[member]);
        if prior.status == STATUS_UNKNOWN || daily_total(&flow) > daily_total(&prior) {
            prior = flow;
        }
    }
    let winner = holder.unwrap_or(winner);
    let abroad = if winner == 0 {
        scope_winner(model, own_iso, members, foreign, line_ranked, category)
    } else {
        0
    };
    let (flows, source) = if winner != 0 {
        (domestic, winner)
    } else {
        (foreign, abroad)
    };
    // A neighbour's timetable counts only above the line's class prior.
    let line_value = (source != 0).then(|| scope_value(model, members, flows, source, category));
    let counts = winner != 0
        || line_value
            .as_ref()
            .is_some_and(|value| daily_total(value) > daily_total(&prior));
    // A count the corridor partition shared among the line's tracks (`twin_tracks`), passengers or
    // freight, the country's timetable or a neighbour's, is each track's own: summed over a
    // cross-section and divided again it counted a train twice where the sections disagreed (a
    // third track beyond the others' midpoints, a piece under 30 m beside a long one; reviews of
    // 2026-12-04). A track of the section that took no share carries none, marked so that no run
    // median spreads trains onto it either.
    if counts {
        let shared = |member: usize| {
            let flow = category(&flows[member]);
            flow.status != STATUS_UNKNOWN
                && flow.source_id == source
                && flow.matching & MATCHING_SHARED_BY_TRACKS != 0
        };
        if members.iter().any(|&member| shared(member)) {
            return if shared(own) {
                scope_value(model, &[own], flows, source, category)
            } else {
                CategoryFlow {
                    periods: [0.0; 3],
                    missing_calendar_estimate: [0.0; 3],
                    status: STATUS_ESTIMATED,
                    source_id: source,
                    matching: MATCHING_SHARED_BY_TRACKS,
                    stop: 0,
                }
            };
        }
    }
    // The class prior is for a line no timetable of its country reaches (the Paris to Marseille
    // line's 40 trains a day at Livron read the prior of 80 while one of its two tracks carried
    // them; France audit 2026-12-02).
    let (line, from_prior) = match line_value {
        Some(value) if counts => (value, false),
        _ => (prior, true),
    };
    // Class priors and whole-line guessed freight proxies are shared only among eligible tracks
    // so downstream eligibility checks do not throw away the share of an ineligible twin; a
    // passenger train runs on no track mapped freight-only, whatever counted it.
    let split_among_eligible =
        from_prior || !is_freight || GUESSED_TRAIN_SOURCES.contains(&line.source_id);
    if split_among_eligible && (!allows(own) || capable_count == 0) {
        return CategoryFlow {
            periods: [0.0; 3],
            missing_calendar_estimate: [0.0; 3],
            status: STATUS_ESTIMATED,
            source_id: 0,
            matching: 0,
            stop: 0,
        };
    }
    let divisor = if split_among_eligible {
        capable_count as f64
    } else {
        tracks
    };
    // A count divided among the section's tracks, a prior's or a whole line's, is each track's
    // own, marked so that no run median undoes the division: a 1 km track's 800 m alone took 80
    // and its 200 m beside a twin 40, and the run's median put the 80 back there, 120 over the
    // overlap in the emission and the national fit (review of 2026-12-05).
    let matching = if divisor > 1.0 {
        line.matching | MATCHING_SHARED_BY_TRACKS
    } else {
        line.matching
    };
    CategoryFlow {
        periods: line.periods.map(|value| value / divisor),
        missing_calendar_estimate: line.missing_calendar_estimate.map(|value| value / divisor),
        matching,
        ..line
    }
}

/// What is left of a count once a part is taken from it, none where the rest is a floating residue
/// of the subtraction, under a billionth of the count: a residue is no train, and as an emission it
/// fell under the sources' floor (US freight beside its timetabled passenger trains at -100.7 dB in
/// Chicago's 131:190 stopped the 2024 build; review of 2026-12-05).
pub(super) fn remainder(count: f64, part: f64) -> f64 {
    let left = count - part;
    if left <= 1e-9 * count.abs().max(part.abs()) {
        0.0
    } else {
        left
    }
}

/// Subtract per-period passenger trains from a crossing's measured END totals,
/// conserving `target_daily` without creating phantom daytime or night freight.
pub(super) fn subtract_passenger_periods(
    total: [f64; 3],
    passenger: [f64; 3],
    target_daily: f64,
) -> [f64; 3] {
    if target_daily <= 0.0 {
        return [0.0; 3];
    }
    let raw = [0, 1, 2].map(|p| remainder(total[p], passenger[p]));
    let raw_sum: f64 = raw.iter().sum();
    if raw_sum <= 1e-12 {
        return [0.0; 3];
    }
    let scale = target_daily / raw_sum;
    [raw[0] * scale, raw[1] * scale, raw[2] * scale]
}

pub(crate) fn allocate_over_parallel_tracks(
    model: &RailModel,
    rows: &mut [Expanded],
    square: crate::osm::geometry::Square,
) {
    if !rows
        .iter()
        .any(|row| row.service == 0 && row.child.resolved_section.is_none())
    {
        for row in rows.iter_mut() {
            if row.service == 0
                && let Some(resolved) = row.child.resolved_section
            {
                row.child.traffic = resolved;
            }
        }
        return;
    }
    let tracks = project_tracks(rows, square);
    let segments: Vec<Option<LineSegment>> = rows
        .iter()
        .zip(tracks)
        .map(|(row, ends)| {
            ends.map(|ends| LineSegment {
                ends,
                tags: LineTags {
                    rail_type: row.rail_type,
                    usage: row.usage,
                    corridor: &row.corridor,
                    corridor_name: &row.corridor_name,
                },
            })
        })
        .collect();
    let (mut sections, turnouts) = cross_sections(&segments);
    drop(segments);
    // Members by way, so that a section's sums do not depend on the order of the square's rows.
    for members in &mut sections {
        members[1..].sort_by_key(|&member| (rows[member].osm_id, member));
    }
    let domestic: Vec<RowTraffic> = rows.iter().map(|row| row.child.traffic).collect();
    let foreign: Vec<RowTraffic> = rows.iter().map(|row| row.child.foreign).collect();
    let priors: Vec<RowTraffic> = rows.iter().map(|row| row.prior).collect();
    let modes: Vec<u8> = rows.iter().map(|row| row.traffic_mode).collect();
    let takes_freight: Vec<bool> = rows.iter().map(|row| row.takes_guessed_freight).collect();
    let routed: Vec<bool> = rows.iter().map(|row| row.on_passenger_route).collect();
    let evidence = TrackEvidence {
        model,
        domestic: &domestic,
        foreign: &foreign,
        priors: &priors,
    };
    for (index, row) in rows.iter_mut().enumerate() {
        if row.service != 0 {
            continue;
        }
        let members = &sections[index];
        // A passenger route mapped on one track of a line runs on the line.
        row.on_passenger_route = members.iter().any(|&member| routed[member]);
        if let Some(resolved) = row.child.resolved_section {
            row.child.traffic = resolved;
            continue;
        }
        let passenger = track_share(
            &evidence,
            row.country_iso,
            members,
            |t| t.passenger,
            index,
            false,
            |member| carries_passengers(modes[member]),
        );
        let freight = track_share(
            &evidence,
            row.country_iso,
            members,
            |t| t.freight,
            index,
            true,
            |member| takes_freight[member],
        );
        row.child.traffic = RowTraffic { passenger, freight };
    }
    // A track of a line that the line's count reaches beside it, turning off its tracks more
    // steeply than they run (a turnout, a crossover, a connecting curve with the line's number),
    // is none of its running tracks within the line's gate: it takes no class prior there, where
    // it read the prior on top of the timetable beside it (Grok 2 of the review of 2026-12-05).
    // The class prior is for a line no count reaches.
    let counted = |flow: &CategoryFlow| {
        flow.status != STATUS_UNKNOWN
            && flow.source_id != 0
            && !GUESSED_TRAIN_SOURCES.contains(&flow.source_id)
            && !model.is_residual(flow.source_id)
    };
    let reached: Vec<[bool; 2]> = rows
        .iter()
        .map(|row| {
            [
                row.service == 0 && counted(&row.child.traffic.passenger),
                row.service == 0 && counted(&row.child.traffic.freight),
            ]
        })
        .collect();
    for (index, other) in turnouts {
        let row = &mut rows[index];
        if row.service != 0 || row.child.resolved_section.is_some() {
            continue;
        }
        let traffic = &mut row.child.traffic;
        for (category, flow) in [&mut traffic.passenger, &mut traffic.freight]
            .into_iter()
            .enumerate()
        {
            if flow.source_id != 0 || flow.status == STATUS_UNKNOWN || !reached[other][category] {
                continue;
            }
            *flow = CategoryFlow {
                periods: [0.0; 3],
                missing_calendar_estimate: [0.0; 3],
                status: STATUS_ESTIMATED,
                source_id: 0,
                matching: MATCHING_SHARED_BY_TRACKS,
                stop: 0,
            };
        }
    }
}

#[cfg(test)]
#[path = "allocation_tests.rs"]
mod allocation_tests;
