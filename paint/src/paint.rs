//! Square corners, block pixels and facade loudness from exact sources, sampled hum and aircraft fields.
//!
//! A square painted in blocks of 16 x 16 pixels. At every block corner each ground source loud
//! there (`popup::candidates::loud`) is evaluated exactly, and the corner's paint taken from them
//! ([`crate::quiet_corners`]). A block's pixels evaluate exactly the loud sources crossing it or
//! the eight blocks around and those its corners choose: each corner's loudest far source of every
//! layer and direction and its loudest until half of each layer (four fifths of a railway's) is
//! traced
//! ([`crate::corner_sources`], [`crate::blocks`]). What is left out is blended from the corners,
//! each layer's and direction's as far as the block's far sources of that direction reach the
//! pixel against the corners' blend of them; where that changes much of the pixel's sound, the
//! pixel traces the corners' loudest sources deeper ([`crate::transfers`], [`crate::traced`]).
//! The quiet hum comes from its points ([`Hum`]), the flights from the corners. Each pixel's
//! loudness (Nden, sone) per layer and in total is the popup's model on those ([`crate::sone`]),
//! or its lattice's loudness carried to its own energies ([`crate::lattice_blend`]). A block
//! hearing only the hum and the flights (no source of its own, no wall) blends its corners'
//! ([`crate::quiet`]); a block no source or screening edge crosses blends from its corners or its
//! coarse lattice where its quadrants' probes agree, and a patch from its lattice where its probe
//! does, as far as a visitor sees ([`crate::block_samples`], [`crate::visible`]).
//! A building's pixels take the mean of its façades, each exposed façade receiver painted as a point,
//! as a click inside it is answered ([`crate::buildings`]).

use crate::blocks::meets;
use crate::buildings::{
    building_levels, building_pixels, facade_points, fill_buildings, prepare_facades,
};
use crate::corner_sources::{Corner, sector_of};
use crate::exact::{Batch, LAYERS, Point, PointBands, evaluate_all, loud_pairs};
use crate::flight_spectra::FlightSpectra;
use crate::flight_streams::fewer_streams;
use crate::flights::{FlightSums, flights_at_corners};
use crate::hum::Hum;
use crate::levels::{Painted, PaintedCells};
use crate::points::PointPainter;
use crate::quiet::QuietBlocks;
use crate::sone::Displays;
use crate::square::Square;
use rayon::prelude::*;
use std::ops::Range;
use std::sync::atomic::AtomicUsize;
use tiles::geo::Mercator;

/// How a square is cut: pixels per side, per block and between the hum's points.
#[derive(Clone, Copy)]
pub struct Grid {
    pub pixels: usize,
    pub block: usize,
    pub hum_spacing: usize,
}

impl Grid {
    /// Indices of a coarser lattice in the block corners, in the same row-major order.
    pub(crate) fn corner_indices(self, spacing: usize) -> impl Iterator<Item = usize> {
        let side = self.pixels / spacing + 1;
        let corner_side = self.pixels / self.block + 1;
        let ratio = spacing / self.block;
        (0..side * side).map(move |at| (at / side) * ratio * corner_side + (at % side) * ratio)
    }

    /// The grid of the map's zoom (12 or 13): blocks of about 100 m and the hum's points about
    /// 400 m apart (790 m put a quiet Dobris pixel's total 1.5 phon over the popup's; at 400 m its
    /// cells over 1 phon went 0.75 -> 0 %; 200 m added five times as much time).
    pub fn at_zoom(zoom: u32) -> Option<Self> {
        match zoom {
            12 => Some(Grid {
                pixels: 512,
                block: 8,
                hum_spacing: 32,
            }),
            13 => Some(Grid {
                pixels: 1024,
                block: 16,
                hum_spacing: 64,
            }),
            _ => None,
        }
    }
}

/// Blocks one pass takes at most (4 rows of 64 at z13, 65,536 pixels).
pub(crate) const PASS_BLOCKS: usize = 256;

/// Pairs a pass may evaluate, as its points' blocks' exact sources bound them: a pass holds about
/// 180 bytes a bounded pair (four passes of four block rows of a Prague square, 35-55 M bounded
/// pairs each, held 47 GB, 9 GB of it the square and its corners), and Prague's centre ran out of
/// memory; Dobříš's passes stay whole (11.8 M bounded pairs at most).
pub(crate) const PASS_PAIRS: usize = 24_000_000;

/// Consecutive runs of items, `bounds[k]` item k's pairs at most: each of at most `most` items whose
/// bounds sum to at most [`PASS_PAIRS`], or a single item.
pub(crate) fn runs_within(bounds: &[usize], most: usize) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let (mut start, mut sum) = (0, 0);
    for (at, &bound) in bounds.iter().enumerate() {
        if at > start && (at - start == most || sum + bound > PASS_PAIRS) {
            runs.push(start..at);
            (start, sum) = (at, 0);
        }
        sum += bound;
    }
    if start < bounds.len() {
        runs.push(start..bounds.len());
    }
    runs
}

/// A pass's outdoor pixels: each one's place in the square and paint.
type PassPixels = Vec<(usize, Painted)>;

/// The weights of four corners (north-west, north-east, south-west, south-east) at `(fx, fy)`.
pub(crate) fn corner_weights(fx: f64, fy: f64) -> [f64; 4] {
    [
        (1.0 - fx) * (1.0 - fy),
        fx * (1.0 - fy),
        (1.0 - fx) * fy,
        fx * fy,
    ]
}

/// Bilinear between four corners (north-west, north-east, south-west, south-east).
pub(crate) fn bilinear(corners: [f64; 4], fx: f64, fy: f64) -> f64 {
    let north = corners[0] * (1.0 - fx) + corners[1] * fx;
    let south = corners[2] * (1.0 - fx) + corners[3] * fx;
    north * (1.0 - fy) + south * fy
}

/// What a square's corners know before its pixels are painted: owned, so the next square's
/// corners can be taken on the cores while this one's pixels are on the card.
pub struct Corners {
    pub(crate) corner_points: Vec<Point>,
    pub(crate) flights: Vec<FlightSums>,
    pub(crate) flight_spectra: FlightSpectra,
    pub(crate) hum: Hum,
    pub(crate) displays: Displays,
    pub(crate) corners: Vec<Corner>,
    pub(crate) corner_bands: Vec<PointBands>,
    pub(crate) corner_band_sums: Vec<[[f64; physics::bands::PERIODS]; LAYERS]>,
    corner_pairs: usize,
    seconds: f64,
}

/// The square's point at pixel coordinates (x, y), in the square's frame.
pub fn metres_at(square: &Square, n: usize, x: f64, y: f64) -> [f64; 2] {
    square.frame.to_metres(Mercator {
        x: f64::from(square.tile.x) + x / n as f64,
        y: f64::from(square.tile.y) + y / n as f64,
    })
}

/// The shorter pixel side (m).
pub(crate) fn shortest_pixel_side_metres(square: &Square, pixels: usize) -> f64 {
    let [a, b] = [0.0, 1.0].map(|at| metres_at(square, pixels, at, at));
    (b[0] - a[0]).abs().min((b[1] - a[1]).abs())
}

/// The pixel (row-major) holding `position` (frame metres), `None` outside the square.
pub(crate) fn pixel_of(square: &Square, n: usize, position: [f64; 2]) -> Option<usize> {
    let mercator = square.frame.to_mercator(position);
    let x = (mercator.x - f64::from(square.tile.x)) * n as f64;
    let y = (mercator.y - f64::from(square.tile.y)) * n as f64;
    let inside = |v: f64| (0.0..n as f64).contains(&v);
    (inside(x) && inside(y)).then(|| y as usize * n + x as usize)
}

/// The frame's rectangle over pixel coordinates (x0, y0) to (x1, y1).
pub(crate) fn rectangle_at(
    square: &Square,
    n: usize,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> ([f64; 2], [f64; 2]) {
    let (a, b) = (metres_at(square, n, x0, y0), metres_at(square, n, x1, y1));
    (
        [a[0].min(b[0]), a[1].min(b[1])],
        [a[0].max(b[0]), a[1].max(b[1])],
    )
}

/// The square's block corners as points, row-major from the north-west, `pixels / block + 1` a side.
pub fn corner_points(square: &Square, grid: Grid) -> Result<Vec<Point>, String> {
    lattice_points(square, grid.pixels, grid.block)
}

/// Points on a regular pixel lattice, including its shared square edges.
pub(crate) fn lattice_points(
    square: &Square,
    pixels: usize,
    spacing: usize,
) -> Result<Vec<Point>, String> {
    let side = pixels / spacing + 1;
    (0..side * side)
        .into_par_iter()
        .map(|at| {
            let (x, y) = ((at % side) * spacing, (at / side) * spacing);
            Point::at(square, metres_at(square, pixels, x as f64, y as f64))
        })
        .collect()
}

/// The square's corners: each one's sources loud there evaluated exactly and ranked, its flights,
/// the hum, the flights' spectra; `None` for a square that is silent everywhere.
pub fn corners_of(
    square: &Square,
    grid: Grid,
    batch: Option<&dyn Batch>,
) -> Result<Option<Corners>, String> {
    let n = grid.pixels;
    let rectangle = |x0: f64, y0: f64, x1: f64, y1: f64| rectangle_at(square, n, x0, y0, x1, y1);
    let no_flights = (square.aircraft.iter()).all(|tile| tile.fine.is_none() && tile.far.is_none())
        && square.rolls.is_empty();
    if square.candidates.is_empty() {
        let (low, high) = rectangle(0.0, 0.0, n as f64, n as f64);
        // Empty aircraft files still assess buildings: an unexposed facade remains unassessed.
        if no_flights
            || (!square.has_aircraft_boxes()
                && square.rolls.is_empty()
                && square.obstacles.is_open_rectangle(low, high))
        {
            return Ok(None);
        }
    }
    let started = std::time::Instant::now();
    let corner_points = corner_points(square, grid)?;
    let spectral_points: Vec<Point> = grid
        .corner_indices(2 * grid.block)
        .map(|at| corner_points[at].clone())
        .collect();
    let ((flights, (flight_spectra, displays)), ground) = rayon::join(
        || {
            rayon::join(
                || flights_at_corners(square, grid, &corner_points, batch),
                || {
                    rayon::join(
                        || FlightSpectra::from_points(square, n, 2 * grid.block, &spectral_points),
                        || Displays::of(square),
                    )
                },
            )
        },
        || -> Result<_, String> {
            let evaluate_corners_range = |range: Range<usize>| -> Result<
                (Vec<Corner>, Vec<PointBands>, usize),
                String,
            > {
                let points = &corner_points[range];
                let pairs = loud_pairs(square, points);
                let count = pairs.len();
                let evaluated = evaluate_all(square, points, &pairs, batch)?;
                let mut starts = vec![0usize; points.len() + 1];
                for pair in &pairs {
                    starts[pair.point as usize + 1] += 1;
                }
                for k in 0..points.len() {
                    starts[k + 1] += starts[k];
                }
                let mut corners: Vec<Corner> =
                    (0..points.len()).map(|_| Corner::default()).collect();
                corners.par_iter_mut().enumerate().for_each(|(k, corner)| {
                    let point = &points[k];
                    let range = starts[k]..starts[k + 1];
                    for (pair, energy) in pairs[range.clone()].iter().zip(&evaluated.pairs[range]) {
                        let index = pair.candidate;
                        let candidate = &square.candidates[index as usize];
                        let slant_distance_m = if crate::sone::needs_slant(candidate.layer) {
                            square.slant_distance_m(index, point)
                        } else {
                            f64::INFINITY
                        };
                        corner.add(
                            (
                                candidate.layer as usize,
                                sector_of(candidate.offset_from(point.position)),
                            ),
                            (index, candidate.group_key),
                            (*energy, slant_distance_m),
                        );
                    }
                });
                Ok((corners, evaluated.bands, count))
            };
            let (mut corners, corner_bands, corner_pairs) =
                if batch.is_some() && corner_points.len() >= 1024 {
                    let step = corner_points.len().div_ceil(crate::passes::PASSES_AT_ONCE);
                    let runs: Vec<Range<usize>> = (0..corner_points.len())
                        .step_by(step)
                        .map(|start| start..(start + step).min(corner_points.len()))
                        .collect();
                    // Run as Rayon jobs rather than native threads so a one-thread Rayon pool
                    // cannot deadlock waiting on `loud_pairs`, and preparation stays in its pool.
                    let chunks: Vec<_> = runs
                        .par_iter()
                        .map(|range| evaluate_corners_range(range.clone()))
                        .collect::<Result<_, String>>()?;
                    let mut corners = Vec::with_capacity(corner_points.len());
                    let mut bands = Vec::with_capacity(corner_points.len());
                    let mut total_pairs = 0usize;
                    for (chunk_corners, chunk_bands, count) in chunks {
                        corners.extend(chunk_corners);
                        bands.extend(chunk_bands);
                        total_pairs += count;
                    }
                    (corners, bands, total_pairs)
                } else {
                    evaluate_corners_range(0..corner_points.len())?
                };
            let hum_points: Vec<Point> = grid
                .corner_indices(grid.hum_spacing)
                .map(|at| corner_points[at].clone())
                .collect();
            let loud_energy: Vec<_> = grid
                .corner_indices(grid.hum_spacing)
                .map(|at| {
                    std::array::from_fn(|layer| {
                        let mut sum = [0.0; physics::bands::PERIODS];
                        // Before sorting: identical source order to the independent hum's loud pairs.
                        for ranked in &corners[at].ranked[layer] {
                            for (sum, value) in sum.iter_mut().zip(ranked.energy.mixed) {
                                *sum += value;
                            }
                        }
                        sum
                    })
                })
                .collect();
            // Overlap hum sampling on the card with sorting corners, choosing traced sources and
            // summing corner bands on the cores.
            let corner_side = n / grid.block + 1;
            let reach = 2.0 * grid.block as f64;
            let (hum, corner_band_sums) = rayon::join(
                || {
                    Hum::from_loud(
                        square,
                        n,
                        grid.hum_spacing,
                        &hum_points,
                        &loud_energy,
                        batch,
                    )
                },
                || {
                    let sums: Vec<[[f64; physics::bands::PERIODS]; LAYERS]> = corner_bands
                        .iter()
                        .map(|bands| {
                            std::array::from_fn(|layer| {
                                std::array::from_fn(|period| bands[layer][period].iter().sum())
                            })
                        })
                        .collect();
                    corners.par_iter_mut().enumerate().for_each(|(at, corner)| {
                        for ranked in &mut corner.ranked {
                            ranked.sort_unstable_by(|a, b| {
                                b.lden.total_cmp(&a.lden).then(a.index.cmp(&b.index))
                            });
                        }
                        let x = ((at % corner_side) * grid.block) as f64;
                        let y = ((at / corner_side) * grid.block) as f64;
                        let (low, high) = rectangle(x - reach, y - reach, x + reach, y + reach);
                        corner.choose_traced(|index| {
                            let [a, b] = square.candidates[index as usize].ends_m;
                            meets(a, b, low, high)
                        });
                    });
                    sums
                },
            );
            Ok((corners, corner_bands, corner_band_sums, corner_pairs, hum?))
        },
    );
    let (flights, flight_spectra, displays) = (flights?, flight_spectra?, displays?);
    // The corners' classes of passes in the map's fewer streams, which the pixels blend.
    let flights: Vec<FlightSums> = (flights.into_par_iter())
        .map(|sums| FlightSums {
            energy: sums.energy,
            passes: fewer_streams(&sums.passes),
        })
        .collect();
    let (corners, corner_bands, corner_band_sums, corner_pairs, hum) = ground?;
    let mut near = Vec::new();
    let (low, high) = rectangle(0.0, 0.0, n as f64, n as f64);
    square.index.reaching(low, high, &mut near);
    if near.is_empty() && no_flights && hum.silent() {
        return Ok(None);
    }
    Ok(Some(Corners {
        corner_points,
        flights,
        flight_spectra,
        hum,
        displays,
        corners,
        corner_bands,
        corner_band_sums,
        corner_pairs,
        seconds: started.elapsed().as_secs_f64(),
    }))
}

/// The pool that prepares the buildings' façades beside block sampling and outdoor pixels
/// (`prepare_facades`), shared by the squares painting at once: half the painter's threads.
/// Preparation starts once corner paints are done and runs across both block sampling and outdoor
/// passes so dense squares do not stall waiting for façades. `None` when the pool cannot be built:
/// the preparation then shares the painter's.
fn facade_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    let threads = (rayon::current_num_threads() / 2).max(1);
    let pool = POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .ok()
    });
    pool.as_ref()
}

/// Paints the square's pixels from its corners (`corners_of`).
pub fn paint_pixels(
    square: &Square,
    grid: Grid,
    batch: Option<&dyn Batch>,
    corners: Corners,
) -> Result<PaintedCells, String> {
    let n = grid.pixels;
    let metres = |x: f64, y: f64| metres_at(square, n, x, y);
    let started = std::time::Instant::now();
    let (corners_s, corner_pairs) = (corners.seconds, corners.corner_pairs);
    let painter = PointPainter {
        square,
        grid,
        batch,
        corners,
        pairs: AtomicUsize::new(0),
        points: AtomicUsize::new(0),
        deeper: AtomicUsize::new(0),
        sounds: AtomicUsize::new(0),
    };
    let blocks = n / grid.block;
    let area = grid.block * grid.block;
    // Blocks free of any obstacle run in their reflection/containment window contain no buildings
    // and feed both `QuietBlocks` and the indoor scan without walking their cells twice.
    let open_obstacles: Vec<bool> = (0..blocks * blocks)
        .into_par_iter()
        .map(|at| {
            let (x, y) = ((at % blocks) * grid.block, (at / blocks) * grid.block);
            let (low, high) = rectangle_at(
                square,
                n,
                x as f64,
                y as f64,
                (x + grid.block) as f64,
                (y + grid.block) as f64,
            );
            square.obstacles.is_open_rectangle(low, high)
        })
        .collect();
    const PIXEL_OUTDOOR: u8 = 0;
    const PIXEL_INDOOR: u8 = 1;
    const PIXEL_ZERO_ID: u8 = 2;
    // Paint corners and classify open background blocks on all cores before spawning façade
    // preparation so corner sound assembly does not contend with background threads.
    let (mut quiet, block_ids) = QuietBlocks::corners(&painter, Some(&open_obstacles))?;
    if block_ids.is_empty() {
        let cells = quiet.cells(&painter);
        report_pixels(corners_s, corner_pairs, started, &painter);
        return cells;
    }
    let any_obstacles = block_ids.iter().any(|&block| !open_obstacles[block]);
    // Start the indoor scan and façade preparation alongside block sampling and the outdoor passes:
    // indoor pixels never have `quiet.has_paint` (blended blocks/patches require no screening edge
    // and outdoor probes), and `prepare_facades` needs nothing from `QuietBlocks`.
    let (painter_ref, open_ref) = (&painter, open_obstacles.as_slice());
    let (main, prepared) = std::thread::scope(|scope| {
        let (state_tx, state_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
        let prepared = scope.spawn(move || -> Result<_, String> {
            if !any_obstacles {
                let _ = state_tx.send(Vec::new());
                return Ok((
                    Vec::new(),
                    crate::buildings::FacadeWork::default(),
                    (0usize, 0usize, 0.0f64),
                ));
            }
            let started = std::time::Instant::now();
            let prepare = || -> Result<_, String> {
                let per_block: Vec<(Vec<(usize, u64)>, Vec<usize>)> = (0..blocks * blocks)
                    .into_par_iter()
                    .filter(|&block| !open_ref[block])
                    .map(|block| -> Result<_, String> {
                        let bx = (block % blocks) * grid.block;
                        let by = (block / blocks) * grid.block;
                        let mut inside_buildings = Vec::new();
                        let mut zero_ids = Vec::new();
                        // A block with no screening edge across its pixel centres has uniform
                        // containment for every pixel inside it.
                        let (low, high) = rectangle_at(
                            square,
                            n,
                            bx as f64 + 0.5,
                            by as f64 + 0.5,
                            (bx + grid.block - 1) as f64 + 0.5,
                            (by + grid.block - 1) as f64 + 0.5,
                        );
                        if square.obstacles.has_no_screening_edges(low, high) {
                            if let Some(building) = square
                                .obstacles
                                .enclosing_building_id(metres(bx as f64 + 0.5, by as f64 + 0.5))?
                            {
                                for inside in 0..area {
                                    let at = (by + inside / grid.block) * n
                                        + (bx + inside % grid.block);
                                    if building != 0 {
                                        inside_buildings.push((at, building));
                                    } else {
                                        zero_ids.push(at);
                                    }
                                }
                            }
                            return Ok((inside_buildings, zero_ids));
                        }
                        // Check 4x4 sub-blocks before per-pixel walks to skip open quadrants.
                        let sub = (grid.block / 4).max(1);
                        let mut patch_building = [Option::<Option<u64>>::None; 16];
                        if grid.block == 4 * sub {
                            for py in 0..4 {
                                for px in 0..4 {
                                    let (x0, y0) = (bx + px * sub, by + py * sub);
                                    let (plow, phigh) = rectangle_at(
                                        square,
                                        n,
                                        x0 as f64 + 0.5,
                                        y0 as f64 + 0.5,
                                        (x0 + sub - 1) as f64 + 0.5,
                                        (y0 + sub - 1) as f64 + 0.5,
                                    );
                                    if square.obstacles.has_no_screening_edges(plow, phigh) {
                                        patch_building[py * 4 + px] = Some(
                                            square.obstacles.enclosing_building_id(metres(
                                                x0 as f64 + 0.5,
                                                y0 as f64 + 0.5,
                                            ))?,
                                        );
                                    }
                                }
                            }
                        }
                        for inside in 0..area {
                            let dx = inside % grid.block;
                            let dy = inside / grid.block;
                            let (x, y) = (bx + dx, by + dy);
                            let at = y * n + x;
                            let found = if grid.block == 4 * sub {
                                match patch_building[(dy / sub) * 4 + dx / sub] {
                                    Some(known) => known,
                                    None => square
                                        .obstacles
                                        .enclosing_building_id(metres(x as f64 + 0.5, y as f64 + 0.5))?,
                                }
                            } else {
                                square
                                    .obstacles
                                    .enclosing_building_id(metres(x as f64 + 0.5, y as f64 + 0.5))?
                            };
                            if let Some(building) = found {
                                // An id of 0 is no building to a point (`Point::own_footprint`).
                                if building != 0 {
                                    inside_buildings.push((at, building));
                                } else {
                                    zero_ids.push(at);
                                }
                            }
                        }
                        Ok((inside_buildings, zero_ids))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let mut pixel_state = vec![PIXEL_OUTDOOR; n * n];
                let mut indoor = Vec::new();
                for (inside_buildings, zero_ids) in per_block {
                    for &(at, _) in &inside_buildings {
                        pixel_state[at] = PIXEL_INDOOR;
                    }
                    for at in zero_ids {
                        pixel_state[at] = PIXEL_ZERO_ID;
                    }
                    indoor.extend(inside_buildings);
                }
                let _ = state_tx.send(pixel_state);
                if indoor.is_empty() {
                    return Ok((
                        Vec::new(),
                        crate::buildings::FacadeWork::default(),
                        (0usize, 0usize),
                    ));
                }
                let buildings = building_pixels(square, n, indoor);
                let facades = facade_points(square, n, &buildings)?;
                let (receivers, across_the_edge) = (
                    facades.len(),
                    facades.iter().filter(|facade| facade.exact).count(),
                );
                let work = prepare_facades(painter_ref, facades)?;
                Ok((buildings, work, (receivers, across_the_edge)))
            };
            let (buildings, work, (receivers, across_the_edge)) = match facade_pool() {
                Some(pool) => pool.install(prepare)?,
                None => prepare()?,
            };
            let counts = (receivers, across_the_edge, started.elapsed().as_secs_f64());
            Ok((buildings, work, counts))
        });
        let main = || -> Result<Option<Vec<(Range<usize>, PassPixels)>>, String> {
            quiet.sample(&painter, block_ids)?;
            if quiet.known_blocks.iter().all(|&quiet| quiet) {
                return Ok(None);
            }
            let pixel_state = state_rx.recv().unwrap_or_default();
            let is_indoor = |at: usize| pixel_state.get(at).copied() == Some(PIXEL_INDOOR);
            let is_zero_id = |at: usize| pixel_state.get(at).copied() == Some(PIXEL_ZERO_ID);
            // Every outdoor pixel, a run of blocks at a time (four block rows, fewer where their
            // pairs would pass PASS_PAIRS), skipping already-known indoor pixels and reusing their
            // containment proof.
            let pass_of = |run: Range<usize>| -> Result<PassPixels, String> {
                let block_ids: Vec<usize> = run.filter(|&at| !quiet.known_blocks[at]).collect();
                if block_ids.is_empty() {
                    return Ok(Vec::new());
                }
                let pass: Vec<_> = (block_ids.par_iter())
                    .map_init(Vec::new, |near, &at| quiet.block(&painter, near, at))
                    .collect();
                // The pass's outdoor pixels block by block: block slot and square index.
                let places: Vec<(usize, usize)> = (0..block_ids.len() * area)
                    .map(|k| {
                        let (slot, inside) = (k / area, k % area);
                        let at = block_ids[slot];
                        let x = (at % blocks) * grid.block + inside % grid.block;
                        let y = (at / blocks) * grid.block + inside / grid.block;
                        (slot, y * n + x)
                    })
                    .filter(|&(_, at)| !is_indoor(at) && !quiet.has_paint(&painter, at))
                    .collect();
                if places.is_empty() {
                    return Ok(Vec::new());
                }
                let points: Vec<Point> = (places.par_iter())
                    .map(|&(_, at)| {
                        let position = metres((at % n) as f64 + 0.5, (at / n) as f64 + 0.5);
                        if is_zero_id(at) {
                            Point::at(square, position)
                        } else {
                            Point::outdoors_at(square, position)
                        }
                    })
                    .collect::<Result<_, String>>()?;
                let known = |at, energies: &_| quiet.loudness_from(&painter, at, energies);
                let painted = painter.paint_beside(&pass, &points, &places, &known, None)?;
                Ok((painted.into_iter().zip(&places))
                    .filter_map(|(paint, &(_, at))| paint.map(|paint| (at, paint)))
                    .collect())
            };
            let bounds: Vec<usize> = quiet
                .most_source_counts
                .par_iter()
                .enumerate()
                .map(|(block, &count)| {
                    if quiet.known_blocks[block] || count == 0 {
                        return 0;
                    }
                    let remaining = (0..area)
                        .filter(|&inside| {
                            let x = (block % blocks) * grid.block + inside % grid.block;
                            let y = (block / blocks) * grid.block + inside / grid.block;
                            let at = y * n + x;
                            !is_indoor(at) && !quiet.has_paint(&painter, at)
                        })
                        .count();
                    count * remaining
                })
                .collect();
            let painted = painter.in_passes(runs_within(&bounds, PASS_BLOCKS), pass_of)?;
            Ok(Some(painted))
        };
        let main = main();
        let prepared =
            (prepared.join()).unwrap_or_else(|_| Err("the façades' preparation panicked".into()));
        (main, prepared)
    });
    let painted = main?;
    let Some(painted) = painted else {
        let _ = prepared?;
        let cells = quiet.cells(&painter);
        report_pixels(corners_s, corner_pairs, started, &painter);
        return cells;
    };
    let (buildings, work, (receivers, across_the_edge, prepared_s)) = prepared?;
    let mut pixels: Vec<Option<Painted>> = vec![None; n * n];
    for (_, outdoor) in painted {
        for (at, paint) in outdoor {
            pixels[at] = Some(paint);
        }
    }
    let facades_started = std::time::Instant::now();
    let levels = building_levels(&painter, &quiet, work)?;
    eprintln!(
        "qm-paint: façades {:.1} s after the pixels, prepared in {prepared_s:.1} s beside them ({receivers} receivers of {} buildings, {across_the_edge} of them of buildings across the edge)",
        facades_started.elapsed().as_secs_f64(),
        buildings.len(),
    );
    fill_buildings(&mut pixels, buildings, &levels);
    let cells = PaintedCells::from_painted(pixels.into_par_iter().enumerate().map(
        |(at, pixel)| match pixel {
            Some(paint) => Some(paint),
            None if quiet.has_paint(&painter, at) => Some(quiet.paint_at(&painter, at)),
            None => None,
        },
    ))?;
    report_pixels(corners_s, corner_pairs, started, &painter);
    Ok(cells)
}

fn report_pixels(
    corners_s: f64,
    corner_pairs: usize,
    started: std::time::Instant,
    painter: &PointPainter,
) {
    eprintln!(
        "qm-paint: hum and corners {corners_s:.1} s ({corner_pairs} pairs), pixels {:.1} s ({} pairs at {} points, {} of them deeper, {} sounds)",
        started.elapsed().as_secs_f64(),
        painter.pairs.load(std::sync::atomic::Ordering::Relaxed),
        painter.points.load(std::sync::atomic::Ordering::Relaxed),
        painter.deeper.load(std::sync::atomic::Ordering::Relaxed),
        painter.sounds.load(std::sync::atomic::Ordering::Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs keep the items' order and cut at `most` items or before the pairs pass [`PASS_PAIRS`];
    /// an item over it stands alone.
    #[test]
    fn runs_cut_at_their_count_and_their_pairs() {
        let half = PASS_PAIRS / 2;
        assert_eq!(runs_within(&[1, 1, 1, 1, 1], 2), vec![0..2, 2..4, 4..5]);
        assert_eq!(runs_within(&[half, half, 1, half], 10), vec![0..2, 2..4]);
        assert_eq!(
            runs_within(&[1, 3 * PASS_PAIRS, 1], 10),
            vec![0..1, 1..2, 2..3]
        );
        assert!(runs_within(&[], 4).is_empty());
    }

    /// Preparing corners with a `Batch` on a one-thread Rayon pool must run every corner range on
    /// that installed pool thread (native corner threads in `6d9c8e5c` ran outside the pool,
    /// seeing `rayon::current_thread_index() == None` and deadlocking when `RAYON_NUM_THREADS=1`).
    #[test]
    fn painting_with_batch_completes_on_one_thread_rayon_pool() {
        use crate::exact::{Evaluated, Pair, PairEnergy};
        use crate::flight_boxes::{FlightBoxes, FlightRequest};
        use crate::flights::FlightSums;
        use crate::square::Files;
        use physics::bands::{BANDS, PERIODS};
        use physics::weather::{
            COLUMNS, ROWS, WeatherNode, WeatherTable, encode as encode_weather,
        };
        use popup::evaluate::Bands;
        use popup::release::Release;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::thread::ThreadId;
        use tiles::Kind;
        use tiles::geo::TileId;
        use tiles::sources::{Attribute, Layer, Piece, encode as encode_sources};
        use tiles::square::write_tiles;

        struct MockBatch<'a> {
            square: &'a Square<'a>,
            pool_thread: ThreadId,
            checking_corners: AtomicBool,
        }
        impl Batch for MockBatch<'_> {
            fn evaluate(&self, points: &[Point], pairs: &[Pair]) -> Result<Evaluated, String> {
                if self.checking_corners.load(Ordering::Relaxed) {
                    assert_eq!(rayon::current_thread_index(), Some(0));
                    assert_eq!(std::thread::current().id(), self.pool_thread);
                }
                evaluate_all(self.square, points, pairs, None)
            }
            fn pair_spectra(
                &self,
                points: &[Point],
                pairs: &[Pair],
            ) -> Result<Vec<(PairEnergy, Bands)>, String> {
                let evaluated = evaluate_all(self.square, points, pairs, None)?;
                Ok(evaluated
                    .pairs
                    .into_iter()
                    .map(|energy| (energy, [[0.0; BANDS]; PERIODS]))
                    .collect())
            }
            fn loudness(
                &self,
                _input: &[f32],
                offsets: &[u64],
            ) -> Result<Vec<[f32; LAYERS + 1]>, String> {
                Ok(vec![[0.0; LAYERS + 1]; offsets.len()])
            }
            fn flight_sums(
                &self,
                square: &Square,
                boxes: &FlightBoxes,
                requests: &[FlightRequest],
            ) -> Result<Vec<[FlightSums; 2]>, String> {
                requests
                    .iter()
                    .map(|request| boxes.sums(square, request))
                    .collect()
            }
        }

        let root = tempfile::tempdir().unwrap();
        let year = root.path().join("2026");
        std::fs::create_dir(&year).unwrap();
        let weather_bytes = encode_weather(&vec![WeatherNode::default(); ROWS * COLUMNS]);
        std::fs::write(year.join("weather"), &weather_bytes).unwrap();
        tiles::mark_year_complete(&year, br#"{"year":"2026","as_of":"2027-01-01"}"#, "test")
            .unwrap();
        let weather = WeatherTable::parse(&weather_bytes).unwrap();
        let tile = TileId { x: 2212, y: 1387 };
        let attributes = vec![Attribute {
            layer: Layer::Industry,
            height_m: 1.0,
            ground_percent: 0,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            group_key: 1,
            emission: [[80.0; BANDS]; PERIODS],
            display: Vec::new(),
        }];
        let pieces = vec![Piece {
            ends: [[0, 0], [10, 0]],
            attribute: 0,
        }];
        write_tiles(
            &year,
            Kind::Sources,
            &[(tile, encode_sources(&pieces, &attributes, &[]))],
        )
        .unwrap();
        let release = Release::open(root.path(), "2026").unwrap();
        let files = Files::read(&release, tile).unwrap();
        let square = Square::new(&weather, tile, &files).unwrap();
        let grid = Grid::at_zoom(12).unwrap();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        let cells = pool
            .install(|| -> Result<PaintedCells, String> {
                let batch = MockBatch {
                    square: &square,
                    pool_thread: std::thread::current().id(),
                    checking_corners: AtomicBool::new(true),
                };
                let corners = corners_of(&square, grid, Some(&batch))?.expect("non-empty corners");
                batch.checking_corners.store(false, Ordering::Relaxed);
                paint_pixels(&square, grid, Some(&batch), corners)
            })
            .unwrap();
        assert_eq!(cells.nden.len(), grid.pixels * grid.pixels);
    }
}
