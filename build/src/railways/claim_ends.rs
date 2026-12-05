//! Where the claims on a square's running pieces end, the points at which a cross-section's tracks
//! are cut so that every track beside a train stops its prior where the train stops
//! (`cross_sections::partition_cuts`).
use super::cross_sections::LineSegment;
use super::encode::MATCHING_SHARED_BY_TRACKS;
use super::square_intervals::Interval;
use super::topology::Piece;
use std::collections::HashMap;

/// Claim ends this close together along a piece, or this close to its end, are one.
const SAME_END_M: f64 = 0.5;

/// What the claims touching a point of a piece carry: each source with its categories' statuses
/// and whether the corridor partition shared it.
fn carried_at(claims: &[Interval], at: f64) -> Vec<(u16, u8, u8, u8)> {
    let mut carried: Vec<(u16, u8, u8, u8)> = claims
        .iter()
        .filter(|claim| claim.resolved_section.is_none())
        .filter(|claim| claim.from_m <= at + SAME_END_M && claim.to_m >= at - SAME_END_M)
        .map(|claim| {
            (
                claim.source_id,
                claim.passenger_status,
                claim.freight_status,
                claim.matching & MATCHING_SHARED_BY_TRACKS,
            )
        })
        .collect();
    carried.sort_unstable();
    carried.dedup();
    carried
}

/// Each running piece's claim ends, fractions of its segment: every end inside it, and each of its
/// own ends where what the claims there carry differs from every running piece meeting it there
/// (a train stopping where two pieces of its track meet, the track running on; Sol 2 of the review
/// of 2026-12-05), not where a train runs on from piece to piece.
pub(super) fn claim_ends(
    segments: &[Option<LineSegment>],
    claims: &[(Option<&Piece>, &[Interval])],
) -> Vec<Vec<f64>> {
    let carried: Vec<[Vec<(u16, u8, u8, u8)>; 2]> = claims
        .iter()
        .map(|&(piece, claims)| match piece {
            Some(piece) if !claims.is_empty() => {
                [piece.from_m, piece.to_m].map(|at| carried_at(claims, at))
            }
            _ => [Vec::new(), Vec::new()],
        })
        .collect();
    let mut meetings: HashMap<[u64; 2], Vec<(usize, usize)>> = HashMap::new();
    for (row, segment) in segments.iter().enumerate() {
        if let Some(segment) = segment {
            for (end, point) in segment.ends.iter().enumerate() {
                meetings
                    .entry(point.map(f64::to_bits))
                    .or_default()
                    .push((row, end));
            }
        }
    }
    let ends_here = |row: usize, end: usize| {
        let Some(segment) = segments[row].as_ref() else {
            return false;
        };
        let own = &carried[row][end];
        let others: Vec<&Vec<(u16, u8, u8, u8)>> = meetings[&segment.ends[end].map(f64::to_bits)]
            .iter()
            .filter(|&&meeting| meeting != (row, end))
            .map(|&(other, other_end)| &carried[other][other_end])
            .collect();
        (!own.is_empty() || others.iter().any(|carried| !carried.is_empty()))
            && others.iter().all(|carried| *carried != own)
    };
    claims
        .iter()
        .enumerate()
        .map(|(row, &(piece, claims))| {
            let Some(piece) = piece else {
                return Vec::new();
            };
            let span = piece.to_m - piece.from_m;
            if span <= 0.0 || segments[row].is_none() {
                return Vec::new();
            }
            // Many passages end at the same points: each point once, so that a station's rows
            // do not carry hundreds of copies to every track beside them.
            let mut ends: Vec<f64> = claims
                .iter()
                .filter(|claim| claim.resolved_section.is_none())
                .flat_map(|claim| [claim.from_m, claim.to_m])
                .map(|end| (end - piece.from_m) / span)
                .filter(|fraction| *fraction > 0.0 && *fraction < 1.0)
                .chain(
                    [(0, 0.0), (1, 1.0)]
                        .into_iter()
                        .filter(|&(end, _)| ends_here(row, end))
                        .map(|(_, fraction)| fraction),
                )
                .collect();
            ends.sort_by(f64::total_cmp);
            ends.dedup_by(|next, kept| (*next - *kept) * span < SAME_END_M);
            ends
        })
        .collect()
}
