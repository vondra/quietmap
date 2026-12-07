//! Where the claims on a square's running pieces end, the points at which a cross-section's tracks
//! are cut so that every track beside a train stops its prior where the train stops
//! (`cross_sections::partition_cuts`).
use super::cross_sections::LineSegment;
use super::square_intervals::Interval;
use super::topology::Piece;
use std::collections::HashMap;

/// Claim ends this close together along a piece, or this close to its end, are one.
const SAME_END_M: f64 = 0.5;

/// The claims touching an end of a piece: which categories they claim, passengers and freight,
/// and their trains summed in each.
#[derive(Clone, Copy, Default)]
struct EndClaims {
    claimed: [bool; 2],
    trains: [f64; 2],
}

impl EndClaims {
    /// Whether the claims at two ends differ: in the categories they claim, or in their trains by
    /// more than a millionth, so that the same claims summed in another order do not cut.
    fn differ(&self, other: &EndClaims) -> bool {
        self.claimed != other.claimed
            || (0..2).any(|category| {
                let (a, b) = (self.trains[category], other.trains[category]);
                (a - b).abs() > 1e-6 * a.abs().max(b.abs())
            })
    }
}

/// The claims that cut a cross-section: all but those of a crossing's resolved section.
fn counted(claims: &[Interval]) -> impl Iterator<Item = &Interval> {
    claims
        .iter()
        .filter(|claim| claim.resolved_section.is_none())
}

/// Each running piece's claim ends, fractions of its segment: every end inside it, and each of its
/// own ends where it is claimed and a running piece meeting it there carries other categories of
/// claims (a train stopping where two pieces of its track meet, the track running on; Sol 2 of the
/// review of 2026-12-05), not where its trains run on from piece to piece. Asked whether a piece's
/// end was claimed at all and whether that was unique at the node, a freight train running on hid
/// the passenger trains' end, 146.7 of 120 beside them, and a node of two claimed and two
/// unclaimed ends cut nothing (Sol 1, Grok 4 of the sixth reading).
pub(super) fn claim_ends(
    segments: &[Option<LineSegment>],
    claims: &[(Option<&Piece>, &[Interval])],
) -> Vec<Vec<f64>> {
    let claimed: Vec<[EndClaims; 2]> = claims
        .iter()
        .map(|&(piece, claims)| {
            piece.map_or([EndClaims::default(); 2], |piece| {
                [piece.from_m, piece.to_m].map(|at| {
                    let touching = || {
                        counted(claims).filter(move |claim| {
                            claim.from_m <= at + SAME_END_M && claim.to_m >= at - SAME_END_M
                        })
                    };
                    let passenger = || touching().filter(|claim| claim.passenger_status != 0);
                    let freight = || touching().filter(|claim| claim.freight_status != 0);
                    EndClaims {
                        claimed: [passenger().next().is_some(), freight().next().is_some()],
                        trains: [
                            passenger().map(|claim| claim.passenger).sum(),
                            freight().map(|claim| claim.freight).sum(),
                        ],
                    }
                })
            })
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
    let ends_here = |row: usize, end: usize, point: [f64; 2]| {
        let own = claimed[row][end];
        own.claimed != [false; 2]
            && meetings[&point.map(f64::to_bits)]
                .iter()
                .any(|&(other, other_end)| claimed[other][other_end].differ(&own))
    };
    claims
        .iter()
        .zip(segments)
        .enumerate()
        .map(|(row, (&(piece, claims), segment))| {
            let (Some(piece), Some(segment)) = (piece, segment) else {
                return Vec::new();
            };
            let span = piece.to_m - piece.from_m;
            if span <= 0.0 {
                return Vec::new();
            }
            // Many passages end at the same points: each point once, so that a station's rows
            // do not carry hundreds of copies to every track beside them.
            let mut ends: Vec<f64> = counted(claims)
                .flat_map(|claim| [claim.from_m, claim.to_m])
                .map(|end| (end - piece.from_m) / span)
                .filter(|fraction| *fraction > 0.0 && *fraction < 1.0)
                .chain(
                    [0, 1]
                        .into_iter()
                        .filter(|&end| ends_here(row, end, segment.ends[end]))
                        .map(|end| end as f64),
                )
                .collect();
            ends.sort_by(f64::total_cmp);
            ends.dedup_by(|next, kept| (*next - *kept) * span < SAME_END_M);
            ends
        })
        .collect()
}
