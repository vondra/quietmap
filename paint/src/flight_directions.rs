//! A façade receiver's flights through its own horizons. Its wall hides the sky behind it, which
//! the block corners' flights (heard in the open) do not know, and summing every box again at
//! every receiver took several times a square's painting. So the boxes' energy is kept at lattice
//! points by the bearing and elevation their horizons are asked in and by how loud the box is
//! there, before any horizon: the near boxes at the hum's lattice and the others at one four
//! times as wide, weighed as the corners' lattices weigh them (`flight_boxes.rs`). A receiver hears
//! the blend of the lattice points around it through its own horizons, and takes of the corners'
//! blended flights, level by level, what that is of the same sums heard as the corners' flights
//! were: through the horizons of the points where the corners' lattices summed those boxes.

use crate::exact::Point;
use crate::flight_boxes::FlightWeight;
use crate::flight_streams::fewer_streams;
use crate::flights::{FlightSums, tile_heard_at};
use crate::needed_lattice::Lattice;
use crate::paint::Grid;
use crate::square::Square;
use physics::bands::{PERIODS, energy};
use physics::doc29::boxes::PieceAtReceiver;
use physics::ray::Crossing;
use popup::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver, tile_flight_pieces_many};
use popup::aircraft::horizons::{BUILDING_SECTORS, Horizons, RangeHorizons};
use popup::aircraft::rolls::roll_sums;
use popup::aircraft::{FlightPasses, PASS_CLASSES};
use std::f64::consts::TAU;
use std::sync::LazyLock;

/// The flights' Lden in the corners' blend (dB) from which a façade receiver hears them through its
/// own horizons: a wall takes two to three decibels of a building's flights, which under this
/// moves no total of 32 dB or more, from where the map holds its totals, by half a decibel.
pub(crate) const OWN_HORIZONS_FROM_LDEN_DB: f64 = 25.0;
/// Bearings of the sums, eight of the buildings' horizon sectors each.
const BEARINGS: usize = 32;
/// The elevations' limits between the horizon and the zenith (degrees), closer near the horizon
/// where roofs and lateral attenuation act. With 32 bearings the aircraft level of 98 to 100 % of
/// the buildings of five squares in Prague and beside Heathrow lies within 1 dB of the click's,
/// which sums every box at each receiver.
const ELEVATION_LIMITS_DEG: [f64; 13] = [
    1.0, 2.0, 3.5, 5.0, 7.5, 10.0, 15.0, 20.0, 27.0, 35.0, 45.0, 55.0, 70.0,
];
const ELEVATIONS: usize = ELEVATION_LIMITS_DEG.len() + 1;
/// Where a direction's horizons are asked (m from the receiver), beyond every building's edge.
const ASKED_RANGE_M: f64 = 3_000.0;
/// Elevations asked across one of the sums' (at its sixths).
const ASKED_ELEVATIONS: [f64; 3] = [1.0 / 6.0, 0.5, 5.0 / 6.0];

/// Directions asked across one of the sums': the buildings' sectors of its bearing at each of
/// the elevations.
const ASKED: usize = ASKED_ELEVATIONS.len() * BUILDING_SECTORS / BEARINGS;
/// The far boxes' lattice in the hum's spacings: they move across the sky a quarter as fast.
const FAR_LATTICE_HUM_SPACINGS: usize = 4;
/// The sums' directions: each bearing and elevation, and one more for the boxes above the
/// screening ceiling.
const DIRECTIONS: usize = BEARINGS * ELEVATIONS + 1;
/// Pass classes (`popup::aircraft::FlightPasses`, 3 dB each) of one level of the sums, 12 dB: a
/// place's loudest moments come from where the aircraft pass closest, its quiet ones from all
/// around, and a wall does not take the same share of both.
const LEVEL_CLASSES: usize = 4;
/// The classes of the lowest level together (under 30 dB), which hold little of any loudness.
const LOWEST_LEVEL_CLASSES: usize = 20;
const LEVELS: usize = (PASS_CLASSES - LOWEST_LEVEL_CLASSES).div_ceil(LEVEL_CLASSES) + 1;
const _: () = assert!(DIRECTIONS * LEVELS <= u16::MAX as usize);

/// Per elevation band, the three `(up_m, ASKED_RANGE_M.hypot(up_m))` pairs where horizons are asked.
static ASKED_UP_AND_DIST: LazyLock<[[(f64, f64); 3]; ELEVATIONS]> = LazyLock::new(|| {
    std::array::from_fn(|elevation| {
        let low = (elevation.checked_sub(1)).map_or(0.0, |below| ELEVATION_LIMITS_DEG[below]);
        let high = (ELEVATION_LIMITS_DEG.get(elevation))
            .copied()
            .unwrap_or(90.0);
        ASKED_ELEVATIONS.map(|across| {
            let up_m = ASKED_RANGE_M * (low + across * (high - low)).to_radians().tan();
            (up_m, ASKED_RANGE_M.hypot(up_m))
        })
    })
});

/// The level of the sums a pass class belongs to.
fn level_of(class: usize) -> usize {
    match class.checked_sub(LOWEST_LEVEL_CLASSES) {
        Some(above) => above / LEVEL_CLASSES + 1,
        None => 0,
    }
}

/// Per level and period.
type ByLevel = [[f64; PERIODS]; LEVELS];

/// One non-empty `(direction, level)` entry of [`FlightDirections`].
#[derive(Clone, Copy, Default)]
struct DirectionLevel {
    level: u16,
    before_lateral: [f64; PERIODS],
    after_lateral: [f64; PERIODS],
}

/// The energy at one point of the boxes `weight` takes, by direction and level, before any
/// horizon: kept sparsely over only the non-empty `(direction, level)` entries (`after_lateral !=
/// [0.0; PERIODS]`), grouped by ascending direction and ascending level.
struct FlightDirections {
    dir_start: [u16; DIRECTIONS + 1],
    entries: Vec<DirectionLevel>,
}

impl FlightDirections {
    #[inline]
    fn dir(&self, d: usize) -> &[DirectionLevel] {
        &self.entries[self.dir_start[d] as usize..self.dir_start[d + 1] as usize]
    }

    /// Evaluates a batch (`points.len() <= 16`) of lattice points together so each aircraft box is
    /// decoded once per batch while preserving every point's exact tile and box order.
    fn at_batch(
        square: &Square,
        points: &[&Point],
        weight: &dyn Fn(f64) -> f64,
        within_m: f64,
    ) -> Vec<Self> {
        assert!(points.len() <= 16);
        let mut sums = vec![vec![[[0.0; PERIODS]; 2]; DIRECTIONS * LEVELS]; points.len()];
        let rxs: Vec<_> = points
            .iter()
            .map(|p| AircraftReceiver {
                position: p.position,
                altitude_m: p.altitude_m,
            })
            .collect();
        let mut add = |rx: usize, piece: PieceAtReceiver, passing: [f64; PERIODS]| {
            let lat_gain = energy(-piece.lateral_attenuation_db);
            let dir = match piece.asked_m {
                Some([_, [e, n, u]]) => {
                    let b = n.atan2(e).rem_euclid(TAU) / TAU * BEARINGS as f64;
                    let deg = u.atan2(e.hypot(n)).to_degrees();
                    let el = ELEVATION_LIMITS_DEG
                        .iter()
                        .position(|&l| deg < l)
                        .unwrap_or(ELEVATIONS - 1);
                    (b as usize).min(BEARINGS - 1) * ELEVATIONS + el
                }
                None => DIRECTIONS - 1,
            };
            for p in 0..PERIODS {
                let after = piece.before_lateral[p] * lat_gain;
                if let Some(class) = FlightPasses::pass_class(after, passing[p]) {
                    let sum = &mut sums[rx][dir * LEVELS + level_of(class)];
                    sum[0][p] += piece.before_lateral[p];
                    sum[1][p] += after;
                }
            }
        };
        for tile in &square.aircraft {
            let (mut masks, mut files) = ([0u16; 2], [None; 2]);
            for (i, p) in points.iter().enumerate() {
                if let Some((f, boxes)) = tile_heard_at(&square.frame, tile, p.position, within_m) {
                    masks[f] |= 1u16 << i;
                    files[f] = Some(boxes);
                }
            }
            for (mask, boxes) in masks.into_iter().zip(files) {
                if let Some(boxes) = boxes {
                    tile_flight_pieces_many(
                        &boxes,
                        tile.tile,
                        &square.frame,
                        &rxs,
                        mask,
                        weight,
                        &mut add,
                    );
                }
            }
        }
        sums.iter()
            .map(|dense| {
                let (mut dir_start, mut entries) = ([0u16; DIRECTIONS + 1], Vec::new());
                for d in 0..DIRECTIONS {
                    dir_start[d] = entries.len() as u16;
                    for lvl in 0..LEVELS {
                        let [b, a] = dense[d * LEVELS + lvl];
                        if a != [0.0; PERIODS] {
                            entries.push(DirectionLevel {
                                level: lvl as u16,
                                before_lateral: b,
                                after_lateral: a,
                            });
                        }
                    }
                }
                dir_start[DIRECTIONS] = entries.len() as u16;
                FlightDirections { dir_start, entries }
            })
            .collect()
    }
}

#[inline(always)]
fn add_entry(
    out: &mut [ByLevel; 3],
    e: &DirectionLevel,
    w: f64,
    clear_n: [f64; PERIODS],
    lowered: [f64; PERIODS],
) {
    let (lvl, asked_f) = (e.level as usize, ASKED as f64);
    for p in 0..PERIODS {
        let unchanged = e.after_lateral[p] * clear_n[p] / asked_f;
        out[0][lvl][p] += w * (unchanged + lowered[p] / asked_f);
        out[1][lvl][p] += w * unchanged;
        out[2][lvl][p] += w * e.after_lateral[p];
    }
}

/// Of `sums`, each with its weight, heard through `horizons`, per level and period: the energy
/// heard, the part of it that comes past no obstacle, and the energy without horizons. Walks
/// occupied directions in ascending `(direction, sum_index)` order, preserving the exact addition
/// sequence for every `(level, period)`.
fn heard_through(
    sums: &[(&FlightDirections, f64)],
    horizons: &RangeHorizons,
) -> (ByLevel, ByLevel, ByLevel) {
    let (mut out, mut gains) = ([[[0.0; PERIODS]; LEVELS]; 3], [0.0; ASKED]);
    let asked_n = [ASKED as f64; PERIODS];
    let accum_open = |dir: usize, out: &mut [ByLevel; 3]| {
        for &(d, w) in sums {
            for e in d.dir(dir) {
                add_entry(out, e, w, asked_n, [0.0; PERIODS]);
            }
        }
    };
    for bearing in 0..BEARINGS {
        let bearing_max = horizons.bearing_max_up_m(bearing);
        for elevation in 0..ELEVATIONS {
            let dir = bearing * ELEVATIONS + elevation;
            if sums.iter().all(|&(d, _)| d.dir(dir).is_empty()) {
                continue;
            }
            let asked = &ASKED_UP_AND_DIST[elevation];
            let (obs, min_g, max_g) = if asked[0].0 >= bearing_max {
                (0, 1.0, 0.0)
            } else {
                horizons.bearing_gains(bearing, asked, &mut gains)
            };
            if obs == 0 {
                accum_open(dir, &mut out);
                continue;
            }
            let (gains, clear_n) = (&gains[..obs], (ASKED - obs) as f64);
            for &(d, w) in sums {
                for e in d.dir(dir) {
                    let (b, a) = (e.before_lateral, e.after_lateral);
                    if (0..PERIODS).all(|p| b[p] >= 0.0 && b[p] * min_g >= a[p]) {
                        add_entry(&mut out, e, w, asked_n, [0.0; PERIODS]);
                    } else if (0..PERIODS).all(|p| {
                        (b[p].to_bits() == 0 && a[p].to_bits() == 0)
                            || (b[p] >= 0.0 && b[p] * max_g < a[p])
                    }) {
                        let mut lo = [0.0; PERIODS];
                        for &g in gains {
                            for p in 0..PERIODS {
                                lo[p] += b[p] * g;
                            }
                        }
                        add_entry(&mut out, e, w, [clear_n; PERIODS], lo);
                    } else {
                        let (mut cn, mut lo) = ([clear_n; PERIODS], [0.0; PERIODS]);
                        for &g in gains {
                            for p in 0..PERIODS {
                                let past = b[p] * g;
                                let take = past < a[p];
                                lo[p] += if take { past } else { 0.0 };
                                cn[p] += if take { 0.0 } else { 1.0 };
                            }
                        }
                        add_entry(&mut out, e, w, cn, lo);
                    }
                }
            }
        }
    }
    accum_open(DIRECTIONS - 1, &mut out);
    (out[0], out[1], out[2])
}

/// The bytes of the scratches and range tables made for each square (by its address, while it lives),
/// whichever thread made them: the façades are prepared on a pool of their own beside the outdoor
/// pixels.
#[cfg(test)]
pub(crate) mod scratch_bytes {
    use crate::square::Square;
    use std::sync::Mutex;

    static BYTES: Mutex<Vec<(usize, [usize; 2])>> = Mutex::new(Vec::new());

    pub(crate) fn address(square: &Square) -> usize {
        std::ptr::from_ref(square) as usize
    }

    /// `bytes` more of scratch (`which` 0) or of range tables (1) for the square at `address`.
    pub(crate) fn add(address: usize, which: usize, bytes: usize) {
        let mut all = BYTES.lock().unwrap();
        match all.iter_mut().find(|(at, _)| *at == address) {
            Some((_, made)) => made[which] += bytes,
            None => {
                let mut made = [0; 2];
                made[which] = bytes;
                all.push((address, made));
            }
        }
    }

    /// The bytes of scratch and of range tables made for `square` since the last call, forgotten.
    pub(crate) fn take(square: &Square) -> [usize; 2] {
        let address = address(square);
        let mut all = BYTES.lock().unwrap();
        let found = all.iter().position(|(at, _)| *at == address);
        found.map_or([0; 2], |at| all.swap_remove(at).1)
    }
}

/// Reusable per-thread scratch for façade-receiver horizons and (lazily, only when boxes exist)
/// range-prepared screening gains.
pub(crate) struct FacadeFlightScratch {
    horizons: Horizons,
    crossings: Vec<Crossing>,
    range: Option<Box<RangeHorizons>>,
    #[cfg(test)]
    square: usize,
}

impl FacadeFlightScratch {
    #[cfg_attr(not(test), allow(unused_variables))]
    fn new(square: &Square) -> Self {
        #[cfg(test)]
        scratch_bytes::add(
            scratch_bytes::address(square),
            0,
            std::mem::size_of::<Self>(),
        );
        Self {
            horizons: Horizons::empty(),
            crossings: Vec::new(),
            range: None,
            #[cfg(test)]
            square: scratch_bytes::address(square),
        }
    }

    fn rebuild(&mut self, sq: &Square, p: &Point) -> Result<(), String> {
        let (x, alt, own) = (p.position, p.altitude_m, p.own_footprint);
        self.horizons
            .rebuild(&sq.ground, &sq.obstacles, x, alt, own, &mut self.crossings)
    }

    fn prepared_range(&mut self) -> &RangeHorizons {
        let rh = self.range.get_or_insert_with(|| {
            #[cfg(test)]
            scratch_bytes::add(self.square, 1, std::mem::size_of::<RangeHorizons>());
            Box::default()
        });
        rh.prepare(&self.horizons, ASKED_RANGE_M);
        rh
    }
}

/// The centre of the pixel `pixel` (row-major) of `grid` in pixel coordinates.
fn centre_of(grid: Grid, pixel: usize) -> [f64; 2] {
    [pixel % grid.pixels, pixel / grid.pixels].map(|along| along as f64 + 0.5)
}

/// What a square's façade receivers hear the flights through, the near boxes and the others
/// apart: their sums by direction, and those sums heard through the horizons of the points where
/// the corners' lattices summed the same boxes (`flights.rs`: every second block corner the near
/// ones, the hum's points the others), which is what the corners' blend holds. None where the
/// square hears no box.
pub(crate) struct FacadeFlights<'s, 'a> {
    square: &'s Square<'a>,
    grid: Grid,
    lattices: Option<[(Lattice<FlightDirections>, Lattice<ByLevel>); 2]>,
}

impl<'s, 'a> FacadeFlights<'s, 'a> {
    /// For receivers standing at `pixels` (row-major); `corner_points` are the square's block
    /// corners.
    pub fn new(
        square: &'s Square<'a>,
        grid: Grid,
        corner_points: &[Point],
        pixels: &[usize],
    ) -> Result<Self, String> {
        if !square.has_aircraft_boxes() {
            return Ok(FacadeFlights {
                square,
                grid,
                lattices: None,
            });
        }
        let coarse_m = square.frame.east_m_per_unit / grid.pixels as f64 * grid.hum_spacing as f64;
        let receivers: Vec<[f64; 2]> = (pixels.iter())
            .map(|&pixel| centre_of(grid, pixel))
            .collect();
        // The sums at `sums_spacing`, and at `spacing` what they are through its points' horizons.
        let lattices =
            |weight: FlightWeight, within_m: f64, (sums_spacing, spacing): (usize, usize)| {
                let through_at = Lattice::new(grid, spacing, &receivers, &|_, _| Ok(()))?;
                let places = [receivers.as_slice(), &through_at.places()].concat();
                let sums = Lattice::new_batched(grid, sums_spacing, &places, 16, &|chunk| {
                    let weight = |distance_m: f64| weight.at(distance_m, coarse_m);
                    let pts: Vec<_> = chunk.iter().map(|&(_, c)| &corner_points[c]).collect();
                    Ok(FlightDirections::at_batch(square, &pts, &weight, within_m))
                })?;
                let through = Lattice::new(grid, spacing, &receivers, &|corner, place| {
                    let around = sums.around_values(place);
                    let mut sc = FacadeFlightScratch::new(square);
                    sc.rebuild(square, &corner_points[corner])?;
                    Ok(heard_through(&around, sc.prepared_range()).0)
                })?;
                Ok::<_, String>((sums, through))
            };
        let far_sums = FAR_LATTICE_HUM_SPACINGS * grid.hum_spacing;
        let (near, far) = rayon::join(
            || {
                lattices(
                    FlightWeight::Near,
                    3.0 * coarse_m,
                    (grid.hum_spacing, 2 * grid.block),
                )
            },
            || {
                lattices(
                    FlightWeight::Far,
                    AIRCRAFT_REACH_M,
                    (far_sums, grid.hum_spacing),
                )
            },
        );
        Ok(FacadeFlights {
            square,
            grid,
            lattices: Some([near?, far?]),
        })
    }

    /// The flights at `point` standing at `pixel` (row-major) from `blended`, the corners' blend
    /// of the flights there: of each level's energy what the point's horizons leave of the sums
    /// against what the horizons of the corners' lattice points leave, never more than all of it
    /// (a wall adds an obstacle; a lattice point in a yard would otherwise raise the flights of a
    /// wall in the open), its passes lowered where an obstacle stands
    /// ([`FlightSums::heard_as`]). A level the sums do not hold goes as all levels together. The
    /// runways' rolls in the blend are taken as the boxes of their level are; where the square
    /// hears rolls alone they are summed at the receiver. Lazily allocates `scratch` only when
    /// horizons are needed.
    pub fn at_with_scratch(
        &self,
        point: &Point,
        pixel: usize,
        blended: &FlightSums,
        scratch: &mut Option<Box<FacadeFlightScratch>>,
    ) -> Result<FlightSums, String> {
        let square = self.square;
        let merged = |flights: FlightSums| FlightSums {
            passes: fewer_streams(&flights.passes),
            ..flights
        };
        let Some(lattices) = &self.lattices else {
            if square.rolls.is_empty() {
                return Ok(*blended);
            }
            let sc = scratch.get_or_insert_with(|| Box::new(FacadeFlightScratch::new(square)));
            sc.rebuild(square, point)?;
            let receiver = AircraftReceiver {
                position: point.position,
                altitude_m: point.altitude_m,
            };
            let rolls = roll_sums(&square.rolls, &square.frame, receiver, &sc.horizons);
            return Ok(merged((rolls.energy, rolls.passes).into()));
        };
        let sc = scratch.get_or_insert_with(|| Box::new(FacadeFlightScratch::new(square)));
        let place = centre_of(self.grid, pixel);
        let sums = [0, 1].map(|k| lattices[k].0.around_values(place));
        sc.rebuild(square, point)?;
        let (through_own, clear, open) = heard_through(sums.as_flattened(), sc.prepared_range());
        let through_around = [0, 1].map(|k| lattices[k].1.around_values(place));
        // Per period, at each level and last at all together: through the lattice points'
        // horizons, through the point's own, past no obstacle, without horizons.
        let mut through = [[[0.0; 4]; LEVELS + 1]; PERIODS];
        for period in 0..PERIODS {
            for level in 0..LEVELS {
                let mut through_lattice = 0.0;
                for &(values, weight) in through_around.as_flattened() {
                    through_lattice += weight * values[level][period];
                }
                let of_level = [
                    through_lattice,
                    through_own[level][period],
                    clear[level][period],
                    open[level][period],
                ];
                through[period][level] = of_level;
                for (all, of_level) in through[period][LEVELS].iter_mut().zip(of_level) {
                    *all += of_level;
                }
            }
        }
        Ok(merged(blended.heard_as(&|period, class| {
            let [through_lattice, through_own, clear, open] = match through[period][level_of(class)]
            {
                [through_lattice, ..] if through_lattice <= 0.0 => through[period][LEVELS],
                of_level => of_level,
            };
            if through_lattice > 0.0 && open > 0.0 {
                ((through_own / through_lattice).min(1.0), clear / open)
            } else {
                (1.0, 1.0)
            }
        })))
    }
}

#[cfg(test)]
#[path = "flight_directions_tests.rs"]
mod tests;
