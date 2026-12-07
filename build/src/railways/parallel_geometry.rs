//! Identify the tracks of one line running abreast: their line identity, the gates within which
//! two tracks are one line's, and where one runs beside another.

use super::encode::Expanded;

// Sibling gates moved from the retired CZ graph spread (pipeline rail-graph-metrics, reviews of
// 2026-07-15/16): track pairs of one corridor sit 4-10 m apart. Without a shared ref or name a
// tighter radius and heading stand in for identity (CZ: 0 of about 5,000 corridor segments
// carry either); equal tokens allow 50 m and 20 degrees; different tokens are never siblings.
const TOKENLESS_LATERAL_M: f64 = 15.0;
const TOKENLESS_HEADING_DEG: f64 = 10.0;
const SAME_TOKEN_LATERAL_M: f64 = 50.0;
const SAME_TOKEN_HEADING_DEG: f64 = 20.0;
/// The widest gate of a line's tracks, laterally and in heading, within which two routes run
/// together whatever their lines' names: two routes within 50 m make nearly the same noise at a
/// receiver whichever line carries the train, while dropping the stretch takes the trains off
/// both lines, which then read the prior, the larger error (the coordinator's decision of
/// 2026-12-04, after the partition alone dropped 4.7 % of India's ambiguous legs' train-km and
/// 9.9 % of Europe's).
pub(super) const RUNNING_TOGETHER: (f64, f64) = (SAME_TOKEN_LATERAL_M, SAME_TOKEN_HEADING_DEG);

pub(super) fn usage_family(usage: u8) -> u8 {
    // A main-tagged track and its untagged twin (usage 0 and 3) are one corridor.
    if usage == 3 { 0 } else { usage }
}

/// A track's tags that tell its line: kind, use, ref and name.
#[derive(Clone, Copy)]
pub(super) struct LineTags<'a> {
    pub rail_type: u8,
    pub usage: u8,
    pub corridor: &'a str,
    pub corridor_name: &'a str,
}

/// The lateral and heading limits within which two tracks are one line's tracks: the same kind
/// and use, and the same line by their tokens (`same_line_limits`).
pub(super) fn line_gate(a: LineTags, b: LineTags) -> Option<(f64, f64)> {
    if a.rail_type != b.rail_type || usage_family(a.usage) != usage_family(b.usage) {
        return None;
    }
    same_line_limits((a.corridor, a.corridor_name), (b.corridor, b.corridor_name))
}

/// Where the straight segment `other` runs beside the straight segment `track`, both in metres
/// in one plane, within `lateral_limit` metres and `heading_limit` degrees: the stretch of
/// `track`, as fractions of it, whose points' feet on `other` fall on it within the limit, and the
/// affine map from a fraction of `track` to the fraction of `other` at its foot (its values at the
/// track's two ends). One correspondence, a point of the track to its foot on the other, both
/// measures the stretch and maps it, so a share is never emitted onto nothing (a short twin at an
/// angle took half the trains onto a single point; review of 2026-12-04) and a bend of the track
/// maps each of its points once. Two segments meeting at a switch run beside each other up to
/// where they part.
pub(super) fn beside_m(
    track: [[f64; 2]; 2],
    other: [[f64; 2]; 2],
    (lateral_limit, heading_limit): (f64, f64),
) -> Option<([f64; 2], [f64; 2])> {
    let [a, b] = track;
    let [p, q] = other;
    let step = [b[0] - a[0], b[1] - a[1]];
    let along = [q[0] - p[0], q[1] - p[1]];
    let (length, span) = (step[0].hypot(step[1]), along[0].hypot(along[1]));
    if length < 1e-6 || span < 1e-6 {
        return None;
    }
    let unit = [along[0] / span, along[1] / span];
    let forward = step[0] * unit[0] + step[1] * unit[1];
    let across = step[0] * unit[1] - step[1] * unit[0];
    if across.abs().atan2(forward.abs()).to_degrees() >= heading_limit {
        return None;
    }
    // At a fraction s of the track: metres along `other` from its start, and across its line.
    let start = [a[0] - p[0], a[1] - p[1]];
    let along_at = (start[0] * unit[0] + start[1] * unit[1], forward);
    let across_at = (start[0] * unit[1] - start[1] * unit[0], across);
    let mut range = [0.0_f64, 1.0_f64];
    for ((offset, slope), (low, high)) in [
        (along_at, (0.0, span)),
        (across_at, (-lateral_limit, lateral_limit)),
    ] {
        if slope.abs() < 1e-12 {
            if offset < low || offset > high {
                return None;
            }
            continue;
        }
        let (first, second) = ((low - offset) / slope, (high - offset) / slope);
        range = [
            range[0].max(first.min(second)),
            range[1].min(first.max(second)),
        ];
    }
    let map = [along_at.0 / span, (along_at.0 + along_at.1) / span];
    (range[1] - range[0] > 1e-9).then_some((range, map))
}

/// The fraction of the other segment at the foot of `fraction` of the track (`beside_m`'s map).
pub(super) fn foot_fraction(map: [f64; 2], fraction: f64) -> f64 {
    (map[0] + fraction * (map[1] - map[0])).clamp(0.0, 1.0)
}

/// A track's line tokens from its tags: its ref and its name.
pub(crate) fn line_tokens(reference: &str, name: &str) -> (String, String) {
    (reference.trim().to_owned(), name.trim().to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenRel {
    Same,
    Tokenless,
    Conflict,
}

/// How the lines of two tracks relate by their tokens (`line_tokens`): by their refs where both
/// carry one, else by their names where both carry one (a track named `Lehigh Line` without a ref
/// is the line with ref `LEHL` and that name); tokenless where either carries neither; two lines
/// otherwise. A ref is never compared with a name: a track with ref `R1` named `Coast` is not the
/// line whose ref is `Coast` (review of 2026-12-04). One check for snaps, twins, cross-sections
/// and corridor runs.
pub(super) fn line_relation(
    (a_ref, a_name): (&str, &str),
    (b_ref, b_name): (&str, &str),
) -> TokenRel {
    let compare = |a: &str, b: &str| {
        if a == b {
            TokenRel::Same
        } else {
            TokenRel::Conflict
        }
    };
    if !a_ref.is_empty() && !b_ref.is_empty() {
        compare(a_ref, b_ref)
    } else if !a_name.is_empty() && !b_name.is_empty() {
        compare(a_name, b_name)
    } else if (a_ref.is_empty() && a_name.is_empty()) || (b_ref.is_empty() && b_name.is_empty()) {
        TokenRel::Tokenless
    } else {
        TokenRel::Conflict
    }
}

/// The lateral and heading limits within which two tracks are one line's: the same line by its
/// tokens allows 50 m and 20 degrees, no token on either side 15 m and 10 degrees, two lines
/// never.
pub(super) fn same_line_limits(a: (&str, &str), b: (&str, &str)) -> Option<(f64, f64)> {
    match line_relation(a, b) {
        TokenRel::Same => Some((SAME_TOKEN_LATERAL_M, SAME_TOKEN_HEADING_DEG)),
        TokenRel::Tokenless => Some((TOKENLESS_LATERAL_M, TOKENLESS_HEADING_DEG)),
        TokenRel::Conflict => None,
    }
}

/// Metres in one plane for a square, from grid coordinates (Mercator scaled at its middle).
pub(super) fn square_plane(square: crate::osm::geometry::Square) -> impl Fn(i32, i32) -> [f64; 2] {
    let northing =
        (0.5 - (f64::from(square.y) + 0.5) / 512.0) * crate::osm::geometry::EARTH_CIRCUMFERENCE_M;
    let latitude = (2.0
        * (northing / crate::osm::geometry::WEB_MERCATOR_RADIUS_M)
            .exp()
            .atan()
        - std::f64::consts::FRAC_PI_2)
        .to_degrees();
    let scale = latitude.to_radians().cos();
    move |gx: i32, gy: i32| {
        let (x, y) = crate::osm::geometry::grid_to_meters(gx, gy);
        [x * scale, y * scale]
    }
}

/// Each running row's segment in metres, in one plane for the square (none for service track).
pub(super) fn project_tracks(
    rows: &[Expanded],
    square: crate::osm::geometry::Square,
) -> Vec<Option<[[f64; 2]; 2]>> {
    let metres = square_plane(square);
    rows.iter()
        .map(|row| {
            let g = row.child.geom;
            let start = metres(g.start_gx, g.start_gy);
            let end = metres(g.end_gx, g.end_gy);
            let span_m = (end[0] - start[0]).hypot(end[1] - start[1]);
            (row.service == 0 && span_m > 1e-6).then_some([start, end])
        })
        .collect()
}
