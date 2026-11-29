//! The surroundings at every pixel of a map tile: at an outdoor pixel the click's rings around
//! its centre, summed a row of the tile at a time; at a building's pixels the building's own,
//! measured from its outline in its anchor's frame as its click's, so that the tiles it lies in
//! give it one number. Under the painted zoom a cell is the pyramid's mean and no building is a
//! pixel's worth of the map: there every cell counts as outdoor.

use super::click::Boundary;
use super::grid::{Archive, Pixels, Rectangle, SIDE};
use super::{
    RINGS, RingSums, SURROUNDINGS_MAX_ZOOM, SURROUNDINGS_MIN_ZOOM, SURROUNDINGS_RADIUS_M, linear,
    ring_of,
};
use crate::obstacles::{Footprint, FootprintRing, Scene, exterior_anchor_and_seed};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::Path;
use tiles::Kind;
use tiles::geo::{LocalFrame, Mercator, TileId};
use tiles::hm3::{Metric, NO_LEVEL, TILE_PX, lden_energy_cell, sone_cell};
use tiles::obstacles::Obstacles;
use tiles::pmtiles::PmTilesArchive;
use tiles::square::read_tiles;

/// A map tile of one quantity: `archive` holds its total.
pub struct TileRequest<'a> {
    pub archive: &'a Path,
    pub metric: Metric,
    pub zoom: u8,
    pub x: u32,
    pub y: u32,
}

/// The surroundings at each pixel of the tile's row `row`: every cell offset within 200 m adds
/// its shifted row of each plane (the outdoor cells, the assessed ones, their linear quantity) to
/// its ring's row. A row at a time the additions run over neighbouring cells and vectorise: a
/// pixel at a time the same sums took eight times as long. A row's offsets are in its own metres,
/// as a click at one of its pixels measures them.
fn row_means(
    planes: &[Vec<f32>; 3],
    width: usize,
    row: usize,
    reach: [i64; 2],
    metres: [f64; 2],
) -> Vec<Option<f64>> {
    let mut sums = vec![[0f32; TILE_PX]; RINGS * 3];
    for dy in -reach[1]..=reach[1] {
        for dx in -reach[0]..=reach[0] {
            let (east, north) = (dx as f64 * metres[0], dy as f64 * metres[1]);
            let distance_sq = east * east + north * north;
            if distance_sq >= SURROUNDINGS_RADIUS_M * SURROUNDINGS_RADIUS_M {
                continue;
            }
            let ring = ring_of(distance_sq.sqrt()) * 3;
            let from = (row as i64 + reach[1] + dy) as usize * width + (reach[0] + dx) as usize;
            for (plane, to) in planes.iter().zip(&mut sums[ring..ring + 3]) {
                for (to, cell) in to.iter_mut().zip(&plane[from..from + TILE_PX]) {
                    *to += cell;
                }
            }
        }
    }
    (0..TILE_PX)
        .map(|x| {
            let mut rings = RingSums::default();
            for (ring, sums) in sums.chunks_exact(3).enumerate() {
                rings.outdoor[ring] = sums[0][x] as u32;
                rings.assessed[ring] = sums[1][x] as u32;
                rings.sum[ring] = f64::from(sums[2][x]);
            }
            rings.mean()
        })
        .collect()
}

/// A building of the tile: its outline in its anchor's frame, the frame every click in it is
/// answered in, the pixels within 200 m of it and its pixels of the tile.
struct Building {
    pixels: Pixels,
    boundary: Boundary,
    measured: Rectangle,
    tile_pixels: Vec<usize>,
}

/// The tile's 512 x 512 cells in the heatmap's coding, [`NO_LEVEL`] where a click gets no
/// surroundings; `None` when no cell the tile measures is assessed. The archive's deepest zoom
/// is the painted one; the year's obstacles are read for a tile of that zoom only.
pub fn cells(year_root: &Path, request: &TileRequest) -> Result<Option<Vec<u8>>, String> {
    let TileRequest { zoom, x, y, .. } = *request;
    let mut archive = Archive {
        archive: PmTilesArchive::open(request.archive)?,
        zoom,
        metric: request.metric,
        tiles: HashMap::new(),
    };
    let painted_zoom = archive.archive.max_zoom;
    if !(SURROUNDINGS_MIN_ZOOM..=SURROUNDINGS_MAX_ZOOM).contains(&painted_zoom) {
        return Err(format!(
            "no surroundings of an archive painted at zoom {painted_zoom}"
        ));
    }
    if zoom > painted_zoom || x >> zoom != 0 || y >> zoom != 0 {
        return Err(format!("no surroundings tile {zoom}/{x}/{y}"));
    }
    let per_z12_tile = TILE_PX as f64 * 2f64.powi(i32::from(zoom) - 12);
    let (west, north) = (i64::from(x) * SIDE, i64::from(y) * SIDE);
    let tile = Rectangle::between([west, north], [west + SIDE, north + SIDE]);
    let pixels_at = |y: f64| Pixels {
        frame: LocalFrame::at(Mercator {
            x: (west + SIDE / 2) as f64 / per_z12_tile,
            y: y / per_z12_tile,
        }),
        per_z12_tile,
    };
    let pixels = pixels_at((north + SIDE / 2) as f64);
    let at_row = |py: i64| pixels_at(py as f64 + 0.5);
    // The farthest pixel under 200 m away where the tile's are smallest, at its row nearest a pole.
    let reach = [north, north + SIDE - 1]
        .map(|py| {
            at_row(py)
                .metres()
                .map(|metres| (SURROUNDINGS_RADIUS_M / metres).ceil() as i64 - 1)
        })
        .into_iter()
        .fold([0; 2], |reach, row| {
            [0, 1].map(|axis| reach[axis].max(row[axis]))
        });
    let around = Rectangle::between(
        [west - reach[0], north - reach[1]],
        [west + SIDE + reach[0], north + SIDE + reach[1]],
    );

    // The obstacles a click in the tile reads first: its square's and the eight around it.
    let masked = zoom == painted_zoom;
    let parent = TileId::containing(pixels.frame.origin);
    let obstacle_tiles = match masked {
        true => [parent.ring(0), parent.ring(1)].concat(),
        false => Vec::new(),
    };
    let requests: Vec<(TileId, Kind)> =
        (obstacle_tiles.iter().map(|&tile| (tile, Kind::Obstacles))).collect();
    let files = read_tiles(year_root, &requests)?;
    let mut scene = Scene::new(pixels.frame);
    scene.insert_all(
        (obstacle_tiles.iter().zip(&files))
            .map(|(&tile, file)| Ok((tile, file.as_deref().map(Obstacles::parse).transpose()?)))
            .collect::<Result<_, tiles::FormatError>>()
            .map_err(|error| error.to_string())?,
    );
    let centre_of = |at: usize| {
        let (px, py) = tile.pixel(at);
        pixels.centre(px, py)
    };
    let building_ids: Vec<Option<u64>> = match masked {
        true => (0..TILE_PX * TILE_PX)
            .into_par_iter()
            .map(|at| scene.enclosing_building_id(centre_of(at)))
            .collect::<Result<_, String>>()?,
        false => vec![None; TILE_PX * TILE_PX],
    };
    let indoor = (building_ids.iter().enumerate())
        .filter_map(|(at, id)| id.map(|id| (at, id)))
        .collect();
    // A point in none of its record's exteriors keeps the rings around itself, as its click.
    let buildings: Vec<Building> = scene
        .buildings_of_indoor_points(indoor, &centre_of)
        .into_iter()
        .filter_map(|(footprint, tile_pixels)| {
            let (anchor, _) = exterior_anchor_and_seed(&pixels.frame, &footprint)?;
            let own = Pixels {
                frame: LocalFrame::at(anchor),
                per_z12_tile,
            };
            let in_own_frame =
                |point: [f64; 2]| own.frame.to_metres(pixels.frame.to_mercator(point));
            let rings = (footprint.rings.iter())
                .map(|ring| FootprintRing {
                    hole: ring.hole,
                    points: ring.points.iter().copied().map(in_own_frame).collect(),
                })
                .collect();
            let boundary = Boundary::of(Some(&Footprint { rings, ..footprint }));
            let reach = SURROUNDINGS_RADIUS_M;
            let measured = own
                .holding(
                    boundary.low.map(|low| low - reach),
                    boundary.high.map(|high| high + reach),
                )
                .in_the_world_copy_nearest(west, SIDE << zoom);
            Some(Building {
                pixels: own,
                boundary,
                measured,
                tile_pixels,
            })
        })
        .collect();

    // The cells the tile's pixels and its buildings measure.
    let measured = || {
        buildings
            .iter()
            .map(|building| &building.measured)
            .chain([&around])
    };
    let grid = measured().fold(around, |grid, rectangle| grid.with(rectangle));
    // A stored outline fits the steps of every square it crosses, so none is two squares wide.
    let beyond = (grid.width - around.width).max(grid.height - around.height);
    if beyond as f64 > 4.0 * per_z12_tile {
        return Err(format!(
            "a building of tile {zoom}/{x}/{y} is wider than any stored"
        ));
    }
    let cells = archive.cells(&grid)?;
    if cells.iter().all(|&cell| cell == NO_LEVEL) {
        return Ok(None);
    }
    let mut is_measured = vec![false; grid.width * grid.height];
    for (px, py) in measured().flat_map(Rectangle::pixels) {
        is_measured[grid.at(px, py)] = true;
    }
    let rows_of_the_map = 0..SIDE << zoom;
    let outdoor: Vec<bool> = (0..grid.width * grid.height)
        .into_par_iter()
        .map(|at| {
            let (px, py) = grid.pixel(at);
            if !is_measured[at] || !rows_of_the_map.contains(&py) {
                return Ok(false);
            }
            if tile.holds_pixel(px, py) {
                return Ok(building_ids[tile.at(px, py)].is_none());
            }
            Ok(!masked || !scene.in_enclosed_building(pixels.centre(px, py))?)
        })
        .collect::<Result<_, String>>()?;

    let linear_of_cell: [Option<f64>; 256] =
        std::array::from_fn(|byte| linear(request.metric, byte as u8));
    let counted = |at: usize| linear_of_cell[cells[at] as usize].filter(|_| outdoor[at]);
    let plane = |of: &dyn Fn(usize) -> f32| -> Vec<f32> {
        (around.pixels().map(|(px, py)| of(grid.at(px, py)))).collect()
    };
    let planes = [
        plane(&|at| f32::from(outdoor[at])),
        plane(&|at| f32::from(counted(at).is_some())),
        plane(&|at| counted(at).unwrap_or(0.0) as f32),
    ];
    let mut means: Vec<Option<f64>> = (0..TILE_PX)
        .into_par_iter()
        .flat_map_iter(|row| {
            let metres = at_row(north + row as i64).metres();
            row_means(&planes, around.width, row, reach, metres)
        })
        .collect();

    let own: Vec<Option<f64>> = buildings
        .par_iter()
        .map(|building| {
            let (first_column, east_m) = (building.measured.west, building.pixels.metres()[0]);
            let mut rings = RingSums::default();
            let mut distances_sq = vec![0f32; building.measured.width];
            for py in building.measured.north..building.measured.high()[1] {
                let first = building.pixels.centre(first_column, py);
                (building.boundary).distances_sq_along_row(first, east_m, &mut distances_sq);
                for (at, &distance_sq) in (grid.at(first_column, py)..).zip(&distances_sq) {
                    if outdoor[at]
                        && distance_sq < (SURROUNDINGS_RADIUS_M * SURROUNDINGS_RADIUS_M) as f32
                    {
                        let ring = ring_of(f64::from(distance_sq).sqrt());
                        rings.add(ring, linear_of_cell[cells[at] as usize]);
                    }
                }
            }
            rings.mean()
        })
        .collect();
    for (building, own) in buildings.iter().zip(own) {
        for &at in &building.tile_pixels {
            means[at] = own;
        }
    }
    let tile = (means.into_iter())
        .map(|mean| match (mean, request.metric) {
            (None, _) => Ok(NO_LEVEL),
            (Some(sone), Metric::Nden) => Ok(sone_cell(sone)),
            (Some(energy), Metric::Lden) => lden_energy_cell(energy),
        })
        .collect::<Result<Vec<u8>, String>>()?;
    Ok(tile.iter().any(|&cell| cell != NO_LEVEL).then_some(tile))
}
