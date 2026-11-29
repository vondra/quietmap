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
use crate::flights::{FlightSums, tiles_heard};
use crate::needed_lattice::Lattice;
use crate::paint::Grid;
use crate::square::Square;
use physics::bands::{PERIODS, energy};
use physics::doc29::boxes::PieceAtReceiver;
use popup::aircraft::boxes::{AIRCRAFT_REACH_M, AircraftReceiver, tile_flight_pieces};
use popup::aircraft::horizons::{BUILDING_SECTORS, Horizons};
use popup::aircraft::rolls::roll_sums;
use popup::aircraft::{FlightPasses, PASS_CLASSES};
use std::f64::consts::TAU;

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

/// The level of the sums a pass class belongs to.
fn level_of(class: usize) -> usize {
    match class.checked_sub(LOWEST_LEVEL_CLASSES) {
        Some(above) => above / LEVEL_CLASSES + 1,
        None => 0,
    }
}

/// Per level and period.
type ByLevel = [[f64; PERIODS]; LEVELS];

/// The energy at one point of the boxes `weight` takes, by direction and level, before any
/// horizon: per direction (its bearing, then its elevation; the last the boxes above the screening
/// ceiling) and level, per period, the energy before lateral attenuation and after.
struct FlightDirections(Vec<[[f64; PERIODS]; 2]>);

impl FlightDirections {
    /// The boxes within `within_m` of `point`, each weighed by `weight` at its distance.
    fn at(square: &Square, point: &Point, weight: &dyn Fn(f64) -> f64, within_m: f64) -> Self {
        let mut sums = vec![[[0.0; PERIODS]; 2]; DIRECTIONS * LEVELS];
        let receiver = AircraftReceiver {
            position: point.position,
            altitude_m: point.altitude_m,
        };
        for tile in tiles_heard(square, point.position, within_m) {
            let mut add = |piece: PieceAtReceiver, passing: [f64; PERIODS]| {
                let lateral_gain = energy(-piece.lateral_attenuation_db);
                let direction = match piece.asked_m {
                    Some([_, [east_m, north_m, up_m]]) => {
                        let bearing = north_m.atan2(east_m).rem_euclid(TAU) / TAU * BEARINGS as f64;
                        let elevation_deg = up_m.atan2(east_m.hypot(north_m)).to_degrees();
                        let elevation = (ELEVATION_LIMITS_DEG.iter())
                            .position(|&limit| elevation_deg < limit)
                            .unwrap_or(ELEVATIONS - 1);
                        (bearing as usize).min(BEARINGS - 1) * ELEVATIONS + elevation
                    }
                    None => DIRECTIONS - 1,
                };
                for period in 0..PERIODS {
                    let after_lateral = piece.before_lateral[period] * lateral_gain;
                    // A piece without a share of the time is in no class of the passes either.
                    let Some(class) = FlightPasses::pass_class(after_lateral, passing[period])
                    else {
                        continue;
                    };
                    let sum = &mut sums[direction * LEVELS + level_of(class)];
                    sum[0][period] += piece.before_lateral[period];
                    sum[1][period] += after_lateral;
                }
            };
            let frame = &square.frame;
            tile_flight_pieces(&tile.boxes, tile.tile, frame, receiver, weight, &mut add);
        }
        FlightDirections(sums)
    }
}

/// Of `sums`, each with its weight, heard through `horizons`, per level and period: the energy
/// heard, the part of it that comes past no obstacle, and the energy without horizons. Of each
/// direction of each of the sums the lesser of its energy before lateral attenuation less the
/// horizons' loss and its energy with that attenuation is heard
/// (`physics::doc29::screening::screened_sel_db`: the two do not add), the loss asked in each of
/// the buildings' sectors and at three elevations across the direction.
fn heard_through(
    sums: &[(&FlightDirections, f64)],
    horizons: &Horizons,
) -> (ByLevel, ByLevel, ByLevel) {
    let none = [[0.0; PERIODS]; LEVELS];
    let (mut heard, mut clear, mut open) = (none, none, none);
    let sectors = BUILDING_SECTORS / BEARINGS;
    for direction in 0..DIRECTIONS {
        // The horizons' gains toward the direction where something stands in the way; the other
        // askings hear the lateral attenuation alone.
        let mut gains = [0.0; ASKED];
        let mut obstructed = 0;
        let mut asked = false;
        for (level, &(directions, weight)) in
            (0..LEVELS).flat_map(|level| sums.iter().map(move |sum| (level, sum)))
        {
            let [before_lateral, after_lateral] = directions.0[direction * LEVELS + level];
            if after_lateral == [0.0; PERIODS] {
                continue;
            }
            if !asked && direction < DIRECTIONS - 1 {
                let (bearing, elevation) = (direction / ELEVATIONS, direction % ELEVATIONS);
                let low =
                    (elevation.checked_sub(1)).map_or(0.0, |below| ELEVATION_LIMITS_DEG[below]);
                let high = (ELEVATION_LIMITS_DEG.get(elevation))
                    .copied()
                    .unwrap_or(90.0);
                for across in ASKED_ELEVATIONS {
                    let up_m = ASKED_RANGE_M * (low + across * (high - low)).to_radians().tan();
                    for sector in bearing * sectors..(bearing + 1) * sectors {
                        let loss_db = horizons.loss_toward_sector_db(sector, ASKED_RANGE_M, up_m);
                        if loss_db > 0.0 {
                            gains[obstructed] = energy(-loss_db);
                            obstructed += 1;
                        }
                    }
                }
            }
            asked = true;
            for period in 0..PERIODS {
                let mut past_no_obstacle = (ASKED - obstructed) as f64;
                let mut lowered = 0.0;
                for &gain in &gains[..obstructed] {
                    let past = before_lateral[period] * gain;
                    if past < after_lateral[period] {
                        lowered += past;
                    } else {
                        past_no_obstacle += 1.0;
                    }
                }
                let unchanged = after_lateral[period] * past_no_obstacle / ASKED as f64;
                heard[level][period] += weight * (unchanged + lowered / ASKED as f64);
                clear[level][period] += weight * unchanged;
                open[level][period] += weight * after_lateral[period];
            }
        }
    }
    (heard, clear, open)
}

/// A point's horizons.
fn horizons_of(square: &Square, point: &Point) -> Result<Horizons, String> {
    Horizons::build(
        &square.ground,
        &square.obstacles,
        point.position,
        point.altitude_m,
        point.own_footprint,
    )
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
                let sums = Lattice::new(grid, sums_spacing, &places, &|corner, _| {
                    let weight = |distance_m: f64| weight.at(distance_m, coarse_m);
                    let point = &corner_points[corner];
                    Ok(FlightDirections::at(square, point, &weight, within_m))
                })?;
                let through = Lattice::new(grid, spacing, &receivers, &|corner, place| {
                    let around: Vec<_> = sums.at(place).collect();
                    let horizons = horizons_of(square, &corner_points[corner])?;
                    Ok(heard_through(&around, &horizons).0)
                })?;
                Ok::<_, String>((sums, through))
            };
        let far_sums = FAR_LATTICE_HUM_SPACINGS * grid.hum_spacing;
        Ok(FacadeFlights {
            square,
            grid,
            lattices: Some([
                lattices(
                    FlightWeight::Near,
                    3.0 * coarse_m,
                    (grid.hum_spacing, 2 * grid.block),
                )?,
                lattices(
                    FlightWeight::Far,
                    AIRCRAFT_REACH_M,
                    (far_sums, grid.hum_spacing),
                )?,
            ]),
        })
    }

    /// The flights at `point` standing at `pixel` (row-major) from `blended`, the corners' blend
    /// of the flights there: of each level's energy what the point's horizons leave of the sums
    /// against what the horizons of the corners' lattice points leave, never more than all of it
    /// (a wall adds an obstacle; a lattice point in a yard would otherwise raise the flights of a
    /// wall in the open), its passes lowered where an obstacle stands
    /// ([`FlightSums::heard_as`]). A level the sums do not hold goes as all levels together. The
    /// runways' rolls in the blend are taken as the boxes of their level are; where the square
    /// hears rolls alone they are summed at the receiver.
    pub fn at(
        &self,
        point: &Point,
        pixel: usize,
        blended: &FlightSums,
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
            let receiver = AircraftReceiver {
                position: point.position,
                altitude_m: point.altitude_m,
            };
            let rolls = roll_sums(
                &square.rolls,
                &square.frame,
                receiver,
                &horizons_of(square, point)?,
            );
            return Ok(merged((rolls.energy, rolls.passes).into()));
        };
        let place = centre_of(self.grid, pixel);
        let sums: Vec<_> = (lattices.iter())
            .flat_map(|(sums, _)| sums.at(place))
            .collect();
        let (through_own, clear, open) = heard_through(&sums, &horizons_of(square, point)?);
        // Per period, at each level and last at all together: through the lattice points'
        // horizons, through the point's own, past no obstacle, without horizons.
        let mut through = [[[0.0; 4]; LEVELS + 1]; PERIODS];
        for period in 0..PERIODS {
            for level in 0..LEVELS {
                let through_lattice: f64 = (lattices.iter())
                    .flat_map(|(_, through)| through.at(place))
                    .map(|(through, weight)| weight * through[level][period])
                    .sum();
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
