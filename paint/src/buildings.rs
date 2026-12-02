//! A building on the map: the mean of its façades, as a click inside it is answered
//! (`popup::place`). Along each wall, contiguous runs of the click's 5 m exposed façade receivers
//! stay in pairs up to [`MAP_FACADE_PAIR_UP_TO`] receivers (30 m) and widen monotonically to
//! balanced groups of up to [`MAP_FACADE_GROUP_MAX`] (up to 20 m of wall) on longer walls, each
//! represented by its middle receiver (`popup::obstacles::Scene::facade_receivers_grouped`), so
//! every exposed wall stays represented with its full length;
//! each is painted as a point hearing the flights through its own horizons (its wall hides the
//! sky behind it), and their paint averaged by the wall length each stands for gives every pixel
//! of the building its level.

/// Contiguous 5 m click façade receivers kept in pairs along short walls (up to 30 m): measured
/// across nine cities (2,698 buildings), pure groups of four fell to 93.0 % within 1 phon in
/// Bamako and 94.9 % in Colombo on small houses, while keeping short runs in pairs holds 96.3 to
/// 99.7 % in every square.
pub(crate) const MAP_FACADE_PAIR_UP_TO: usize = 6;
/// Maximum number of contiguous 5 m click façade receivers represented by one map receiver along
/// a longer wall (up to 20 m per group).
pub(crate) const MAP_FACADE_GROUP_MAX: usize = 4;

use crate::blocks::meets;
use crate::exact::{LAYERS, Point};
use crate::flight_directions::{FacadeFlights, OWN_HORIZONS_FROM_LDEN_DB};
use crate::flights::{FlightSums, blend_flights};
use crate::levels::Painted;
use crate::paint::{PASS_BLOCKS, metres_at, pixel_of, rectangle_at, runs_within};
use crate::passes::PASSES_AT_ONCE;
use crate::points::PointPainter;
use crate::quiet::QuietBlocks;
use crate::square::Square;
use physics::bands::{energy, lden_energy};
use popup::obstacles::Footprint;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Indoor pixels with one physical exterior, even when the input names several buildings together.
pub(crate) struct BuildingPixels {
    footprint: Footprint,
    pixels: Vec<usize>,
}

pub(crate) fn building_pixels(
    square: &Square,
    n: usize,
    indoor: Vec<(usize, u64)>,
) -> Vec<BuildingPixels> {
    let centre = |pixel: usize| {
        metres_at(
            square,
            n,
            (pixel % n) as f64 + 0.5,
            (pixel / n) as f64 + 0.5,
        )
    };
    (square
        .obstacles
        .buildings_of_indoor_points(indoor, &centre)
        .into_iter())
    .map(|(footprint, pixels)| BuildingPixels { footprint, pixels })
    .collect()
}

/// A façade receiver to paint: its building, its point, the wall length it stands for (m), the
/// pixel whose hum, flights and corner weights it takes, and whether it is painted by the exact
/// path.
pub(crate) struct FacadePoint {
    building: usize,
    point: Point,
    wall_m: f64,
    pixel: usize,
    pub(crate) exact: bool,
}

/// The pixel a façade receiver reads the square's fields at: its own, or for one outside the
/// square the nearest at the edge (only the hum and the flights' spectrum are read there; its
/// rays and flights use its true point).
pub(crate) fn field_pixel(square: &Square, n: usize, position: [f64; 2]) -> usize {
    let pixel = [
        (0.5 + position[0] / square.frame.east_m_per_unit) * n as f64,
        (0.5 - position[1] / square.frame.north_m_per_unit) * n as f64,
    ]
    .map(|value| value.floor().clamp(0.0, (n - 1) as f64) as usize);
    pixel[1] * n + pixel[0]
}

/// Every exposed façade receiver of each building part (`buildings`: each part's footprint and
/// indoor pixels) as a point at its wall. A building with a vertex outside the square has all its
/// receivers painted by the exact path, so that the squares it lies in give it one level; a
/// building with none keeps no level.
pub(crate) fn facade_points(
    square: &Square,
    n: usize,
    buildings: &[BuildingPixels],
) -> Result<Vec<FacadePoint>, String> {
    let points: Vec<Vec<FacadePoint>> = buildings
        .par_iter()
        .enumerate()
        .map(|(index, building_pixels)| -> Result<_, String> {
            let building = &building_pixels.footprint;
            let excluded = square.own_home_plant_candidates(building);
            let crosses_the_edge = (building.rings.iter())
                .flat_map(|ring| &ring.points)
                .any(|&position| pixel_of(square, n, position).is_none());
            let receivers = square.obstacles.facade_receivers_grouped(
                building,
                MAP_FACADE_GROUP_MAX,
                MAP_FACADE_PAIR_UP_TO,
            )?;
            (receivers.into_iter())
                .map(|receiver| {
                    Ok(FacadePoint {
                        building: index,
                        point: Point::on_facade(
                            square,
                            receiver.position,
                            building.id,
                            excluded.clone(),
                        )?,
                        wall_m: receiver.segment_m,
                        pixel: field_pixel(square, n, receiver.position),
                        exact: crosses_the_edge,
                    })
                })
                .collect()
        })
        .collect::<Result<_, String>>()?;
    Ok(points.into_iter().flatten().collect())
}

/// The façade receivers ready for the card: those painted through their blocks, in block order with
/// each block's range, with the flights each hears through its own horizons, and those painted
/// exactly.
#[derive(Default)]
pub(crate) struct FacadeWork {
    blocks: Vec<(usize, Range<usize>)>,
    walls: Vec<(usize, f64)>,
    pixels: Vec<usize>,
    points: Vec<Point>,
    flights: Vec<FlightSums>,
    exact: Vec<FacadePoint>,
}

/// The cores' part of the buildings' levels, which needs neither `QuietBlocks` nor any outdoor
/// pixel and runs while the card samples and paints them: the receivers sorted into their blocks
/// and each one's flights heard through its own horizons. A building across the edge, plus the rare
/// home (>100 m) with an excluded cell outside one of its façade blocks' 3x3 neighbourhood, goes to
/// exact loud pairs at all its receivers, so no excluded cell can sit in a block's corner residual
/// (`left_out`) and a building is computed one way.
pub(crate) fn prepare_facades(
    painter: &PointPainter,
    facade_points: Vec<FacadePoint>,
) -> Result<FacadeWork, String> {
    if facade_points.is_empty() {
        return Ok(FacadeWork::default());
    }
    let (n, side) = (painter.grid.pixels, painter.grid.block);
    let block_of = |pixel: usize| (pixel / n / side) * (n / side) + (pixel % n) / side;
    let needs_exact = |facade: &FacadePoint| {
        if facade.exact {
            return true;
        }
        let Some(excluded) = facade.point.excluded_sources.as_deref() else {
            return false;
        };
        let blocks = n / side;
        let at = block_of(facade.pixel);
        let (i, j) = (at % blocks, at / blocks);
        let b = side as f64;
        let (x, y) = (i as f64 * b, j as f64 * b);
        let (low, high) = rectangle_at(painter.square, n, x - b, y - b, x + 2.0 * b, y + 2.0 * b);
        excluded.iter().any(|&index| {
            let [a, b] = painter.square.candidates[index as usize].ends_m;
            !meets(a, b, low, high)
        })
    };
    let exact_buildings: HashSet<usize> = (facade_points.iter())
        .filter(|facade| needs_exact(facade))
        .map(|facade| facade.building)
        .collect();
    let (exact, mut by_block): (Vec<_>, Vec<_>) =
        (facade_points.into_iter()).partition(|facade| exact_buildings.contains(&facade.building));
    by_block.sort_by_key(|facade| block_of(facade.pixel));
    let mut blocks: Vec<(usize, Range<usize>)> = Vec::new();
    for (k, facade) in by_block.iter().enumerate() {
        let at = block_of(facade.pixel);
        match blocks.last_mut() {
            Some((last, range)) if *last == at => range.end = k + 1,
            _ => blocks.push((at, k..k + 1)),
        }
    }
    let (walls, pixels, points) = unzip_facade_points(by_block);
    // The corners' blend of the flights at a pixel, and whether a wall there is worth hearing them
    // through.
    let blended_at = |pixel: usize| {
        let (_, around, (fx, fy)) = painter.place_of(pixel);
        blend_flights(
            around.map(|corner| &painter.corners.flights[corner]),
            fx,
            fy,
        )
    };
    let behind_walls =
        |blended: &FlightSums| lden_energy(&blended.energy) >= energy(OWN_HORIZONS_FROM_LDEN_DB);
    let heard_behind_walls: Vec<usize> = (pixels.par_iter().copied())
        .filter(|&pixel| behind_walls(&blended_at(pixel)))
        .collect();
    let facade_flights = FacadeFlights::new(
        painter.square,
        painter.grid,
        &painter.corners.corner_points,
        &heard_behind_walls,
    )?;
    let flights: Vec<FlightSums> = (points.par_iter().zip(&pixels))
        .map_init(
            || None,
            |scratch, (point, &pixel)| {
                let blended = blended_at(pixel);
                if behind_walls(&blended) {
                    facade_flights.at_with_scratch(point, pixel, &blended, scratch)
                } else {
                    Ok(blended)
                }
            },
        )
        .collect::<Result<_, String>>()?;
    Ok(FacadeWork {
        blocks,
        walls,
        pixels,
        points,
        flights,
        exact,
    })
}

/// Each building's level: its façade receivers painted as points of their blocks, each standing at a
/// wall and hearing the flights `prepare_facades` found, with a run of their blocks at a time, or by
/// exact loud pairs; their paint averaged by the wall length each stands for.
pub(crate) fn building_levels(
    painter: &PointPainter,
    quiet: &QuietBlocks,
    work: FacadeWork,
) -> Result<HashMap<usize, Painted>, String> {
    let FacadeWork {
        blocks,
        walls,
        pixels,
        points,
        flights,
        exact,
    } = work;
    let bounds: Vec<usize> = (blocks.iter())
        .map(|(at, range)| range.len() * quiet.most_source_counts[*at])
        .collect();
    let most = blocks.len().div_ceil(PASSES_AT_ONCE).min(PASS_BLOCKS);
    let n = painter.grid.pixels;
    let (exact_walls, exact_pixels, exact_points) = unzip_facade_points(exact);
    let regular_pass = |run: Range<usize>| {
        let pass: Vec<_> = blocks[run.clone()]
            .par_iter()
            .map_init(Vec::new, |near, (at, _)| quiet.block(painter, near, *at))
            .collect();
        let (first, last) = (&blocks[run.start].1, &blocks[run.end - 1].1);
        let receivers = first.start..last.end;
        let places: Vec<(usize, usize)> = (blocks[run].iter().enumerate())
            .flat_map(|(slot, (_, range))| range.clone().map(move |k| (slot, k)))
            .map(|(slot, k)| (slot, pixels[k]))
            .collect();
        let points = &points[receivers.clone()];
        let flights = Some(&flights[receivers.clone()]);
        let paint = painter.paint_beside(&pass, points, &places, &|_, _| None, flights, false)?;
        Ok((receivers, paint))
    };
    let run_exact = || {
        crate::etalon::paint_points(
            painter.square,
            n,
            &exact_points,
            &exact_pixels,
            (
                &painter.corners.hum,
                &painter.corners.flight_spectra,
                &painter.corners.displays,
            ),
            painter.batch,
        )
    };
    let (painted, exact_paint) =
        if painter.batch.is_some() && !blocks.is_empty() && !exact_points.is_empty() {
            std::thread::scope(|scope| {
                let exact_handle = scope.spawn(run_exact);
                let painted = painter.in_passes(runs_within(&bounds, most), regular_pass);
                let exact_paint = exact_handle
                    .join()
                    .unwrap_or_else(|_| Err("boundary façades panicked".into()));
                (painted, exact_paint)
            })
        } else {
            (
                painter.in_passes(runs_within(&bounds, most), regular_pass),
                run_exact(),
            )
        };
    let (painted, exact_paint) = (painted?, exact_paint?);
    let mut by_wall = Vec::with_capacity(walls.len() + exact_walls.len());
    for (_, (receivers, paint)) in painted {
        for (&wall, paint) in walls[receivers].iter().zip(paint) {
            by_wall.push((wall, paint.ok_or("a façade receiver was not painted")?));
        }
    }
    by_wall.extend(exact_walls.into_iter().zip(exact_paint));
    Ok(mean_by_wall_length(by_wall))
}

fn unzip_facade_points(facades: Vec<FacadePoint>) -> (Vec<(usize, f64)>, Vec<usize>, Vec<Point>) {
    let mut walls = Vec::with_capacity(facades.len());
    let mut pixels = Vec::with_capacity(facades.len());
    let points = (facades.into_iter())
        .map(|facade| {
            walls.push((facade.building, facade.wall_m));
            pixels.push(facade.pixel);
            facade.point
        })
        .collect();
    (walls, pixels, points)
}

/// Per building the mean of its receivers' paint by the wall length each stands for (`walls`: a
/// receiver's building, its wall length in metres and its paint): each layer's Lden energy, and
/// each layer's and the total's loudness in sone, as the popup reduces a building's façades.
fn mean_by_wall_length(walls: Vec<((usize, f64), Painted)>) -> HashMap<usize, Painted> {
    let mut sums: HashMap<usize, (f64, Painted)> = HashMap::new();
    for ((building, wall_m), (energies, sones)) in walls {
        let (length, (energy_sums, sone_sums)) = sums
            .entry(building)
            .or_insert((0.0, ([0.0; LAYERS], [0.0; LAYERS + 1])));
        *length += wall_m;
        for (sum, energy) in energy_sums.iter_mut().zip(energies) {
            *sum += wall_m * energy;
        }
        for (sum, sone) in sone_sums.iter_mut().zip(sones) {
            *sum += wall_m * sone;
        }
    }
    (sums.into_iter())
        .map(|(building, (length, (energies, sones)))| {
            let mean = (
                energies.map(|sum| sum / length),
                sones.map(|sum| sum / length),
            );
            (building, mean)
        })
        .collect()
}

/// Pixels without an exposed receiver keep their missing level.
pub(crate) fn fill_buildings(
    pixels: &mut [Option<Painted>],
    buildings: Vec<BuildingPixels>,
    levels: &HashMap<usize, Painted>,
) {
    for (index, building) in buildings.into_iter().enumerate() {
        if let Some(level) = levels.get(&index) {
            for at in building.pixels {
                pixels[at] = Some(*level);
            }
        }
    }
}

#[cfg(test)]
#[path = "building_boundary_tests.rs"]
mod boundary_tests;

#[cfg(test)]
#[path = "buildings_tests.rs"]
mod tests;
