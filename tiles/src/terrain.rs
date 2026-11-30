//! `terrain` tiles: the one-arc-second lattice window of a z12 tile with height, imperviousness,
//! forest cover and canopy height per node. The window brackets the tile with floor/ceil node
//! edges, so every point of the tile interpolates from its own tile and neighbours share their
//! seam nodes. Stored as planes in one zstd frame, the heights as the residual of a planar
//! prediction from the west, north and north-west nodes: 0.64 B a node of information in 4 stored
//! raw (measured 2026-10-10: the world 1,108.6 -> 177.1 GB, lossless).
//! A parsed tile holds its nodes decoded, 4 bytes each, as the samplers and the GPU index them.

use crate::FormatError;
use crate::geo::{Mercator, TILES_PER_AXIS, TileId};

/// Lattice nodes per degree of latitude and of longitude.
pub const NODES_PER_DEGREE: i32 = 3600;
/// Height code of a node without data; a sample touching one is refused, never guessed.
pub const HEIGHT_MISSING: u16 = u16::MAX;
/// Imperviousness and forest cover above this percentage mark a node without data.
pub const PERCENT_MAX: u8 = 100;
const MAGIC: &[u8; 8] = b"qmterr2\n";
const HEADER_BYTES: usize = 24;
/// More nodes a side than any tile's window has (at most 320: 316.4 to a tile's width, its two
/// bracketing nodes): a header beyond is not a tile's.
pub const MAX_WINDOW_NODES: u32 = 1024;
/// A decoded node: height code u16 LE, imperviousness, forest cover.
pub const NODE_BYTES: usize = 4;
/// The frame's planes, n bytes each: the height residual's low and high bytes, imperviousness,
/// forest cover, canopy height.
const PLANES: usize = 5;
/// zstd level of a tile: 19 (zstd-9 is 4.6 % larger and builds 13x faster; terrain is rebuilt
/// rarely).
const ZSTD_LEVEL: i32 = 19;

/// Metres of a height code: -500 m + code / 5 (0.2 m steps up to 12,606.8 m), EGM2008.
pub fn height_m_of_code(code: u16) -> f64 {
    -500.0 + f64::from(code) / 5.0
}

/// The height code of a height (m), within the codes' range.
pub fn code_of_height_m(height_m: f64) -> u16 {
    ((height_m + 500.0) * 5.0)
        .round()
        .clamp(0.0, f64::from(HEIGHT_MISSING - 1)) as u16
}

/// A rectangle of lattice nodes: row 0 is the northernmost, column 0 the westernmost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// Global node index of row 0: latitude = north_node / 3600.
    pub north_node: i32,
    /// Global node index of column 0: longitude = west_node / 3600.
    pub west_node: i32,
    pub rows: u32,
    pub columns: u32,
}

impl Window {
    /// The column (fractional, 0 at `west_node`) of Mercator x: across the antimeridian from the
    /// window (a ray's end west of -180 degrees, the frame of a square at its other side) the same
    /// meridian a world away, the column nearest the window.
    #[inline]
    pub fn column_of(&self, x: f64) -> f64 {
        let world = f64::from(360 * NODES_PER_DEGREE);
        let column =
            x * world / f64::from(TILES_PER_AXIS) - world / 2.0 - f64::from(self.west_node);
        (column + world / 2.0).rem_euclid(world) - world / 2.0
    }

    /// The floor/ceil node window of a tile.
    pub fn of_tile(tile: TileId) -> Self {
        let axis = i64::from(TILES_PER_AXIS);
        let longitude_nodes = 360 * i64::from(NODES_PER_DEGREE);
        // Longitude edges have denominator 4096: exact integer floor and ceil.
        let west = i64::from(tile.x) * longitude_nodes / axis - longitude_nodes / 2;
        let east =
            ((i64::from(tile.x) + 1) * longitude_nodes + axis - 1) / axis - longitude_nodes / 2;
        let edge_latitude_nodes = |y: u32| {
            let mercator =
                std::f64::consts::PI * (1.0 - 2.0 * f64::from(y) / f64::from(TILES_PER_AXIS));
            mercator.sinh().atan().to_degrees() * f64::from(NODES_PER_DEGREE)
        };
        let north = edge_latitude_nodes(tile.y).ceil() as i32;
        let south = edge_latitude_nodes(tile.y + 1).floor() as i32;
        Window {
            north_node: north,
            west_node: west as i32,
            rows: (north - south + 1) as u32,
            columns: (east - west + 1) as u32,
        }
    }

    pub fn node_count(self) -> usize {
        self.rows as usize * self.columns as usize
    }
}

/// One node as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    /// See [`height_m_of_code`]; [`HEIGHT_MISSING`] marks a node without data.
    pub height_code: u16,
    /// Imperviousness, 0-100 % (above: no data): the ground factor is G = 1 - imperviousness.
    pub impervious_percent: u8,
    /// Canopy cover, 0-100 % (above: no data).
    pub forest_percent: u8,
    /// Height of the tree canopy above the ground, metres (GLAD 2020 through dev4's rasters).
    pub canopy_m: u8,
}

/// Where a point falls among a window's nodes: its cell's north-west node and the fractions south
/// and east within the cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodePosition {
    pub row: u32,
    pub row_fraction: f64,
    pub column: u32,
    pub column_fraction: f64,
}

/// Ground under one point: bilinear height and ground factor, nearest forest cover and canopy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundSample {
    pub height_m: f64,
    /// CNOSSOS ground factor G in [0, 1]: 0 hard, 1 soft.
    pub ground_factor: f64,
    /// Canopy cover fraction in [0, 1].
    pub forest_cover: f64,
    /// Canopy height above the ground (m).
    pub canopy_m: f64,
}

/// A tile without terrain in a complete release: sea level, hard water, no forest.
pub const OCEAN: GroundSample = GroundSample {
    height_m: 0.0,
    ground_factor: 0.0,
    forest_cover: 0.0,
    canopy_m: 0.0,
};

/// The planar prediction of node (r, c) from its west, north and north-west neighbours (0 off the
/// window), in the u16 ring: encoding stores the height minus it, decoding adds it back.
pub(crate) fn predicted(heights: &[u16], columns: usize, r: usize, c: usize) -> u16 {
    let at = |r: usize, c: usize| heights[r * columns + c];
    let west = if c > 0 { at(r, c - 1) } else { 0 };
    let north = if r > 0 { at(r - 1, c) } else { 0 };
    let north_west = if r > 0 && c > 0 { at(r - 1, c - 1) } else { 0 };
    west.wrapping_add(north).wrapping_sub(north_west)
}

/// Undoes [`predicted`] row by row: the code of every node of a window `columns` wide from its
/// residual's zigzag low and high byte planes, handed to `node` with its index, the west, north
/// and north-west neighbours carried along the row (2.4 times the speed of indexing them per node,
/// measured 2026-10-16 on Prague's 25 tiles).
pub(crate) fn unpredict(low: &[u8], high: &[u8], columns: usize, mut node: impl FnMut(usize, u16)) {
    let mut north_row = vec![0u16; columns];
    for (row, (low_row, high_row)) in low
        .chunks_exact(columns)
        .zip(high.chunks_exact(columns))
        .enumerate()
    {
        let (mut west, mut north_west) = (0u16, 0u16);
        for (column, ((&low, &high), north)) in low_row
            .iter()
            .zip(high_row)
            .zip(north_row.iter_mut())
            .enumerate()
        {
            let zigzag = u16::from(low) | (u16::from(high) << 8);
            let residual = (((zigzag >> 1) as i16) ^ -((zigzag & 1) as i16)) as u16;
            let code = residual.wrapping_add(west.wrapping_add(*north).wrapping_sub(north_west));
            (north_west, *north, west) = (*north, code, code);
            node(row * columns + column, code);
        }
    }
}

/// The bytes of a terrain tile: the header, then one zstd frame of the five planes, row-major,
/// the height residual zigzag-coded (small of either sign: small codes).
pub fn encode(window: Window, nodes: &[Node]) -> Vec<u8> {
    assert_eq!(nodes.len(), window.node_count());
    let (n, columns) = (nodes.len(), window.columns as usize);
    let heights: Vec<u16> = nodes.iter().map(|node| node.height_code).collect();
    let mut planes = vec![0u8; PLANES * n];
    for (at, node) in nodes.iter().enumerate() {
        let residual =
            node.height_code
                .wrapping_sub(predicted(&heights, columns, at / columns, at % columns))
                as i16;
        let zigzag = ((residual << 1) ^ (residual >> 15)) as u16;
        planes[at] = zigzag as u8;
        planes[n + at] = (zigzag >> 8) as u8;
        planes[2 * n + at] = node.impervious_percent;
        planes[3 * n + at] = node.forest_percent;
        planes[4 * n + at] = node.canopy_m;
    }
    let frame = zstd::bulk::compress(&planes, ZSTD_LEVEL).expect("zstd compresses a buffer");
    let mut bytes = Vec::with_capacity(HEADER_BYTES + frame.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&window.north_node.to_le_bytes());
    bytes.extend_from_slice(&window.west_node.to_le_bytes());
    bytes.extend_from_slice(&window.rows.to_le_bytes());
    bytes.extend_from_slice(&window.columns.to_le_bytes());
    bytes.extend_from_slice(&frame);
    bytes
}

/// A parsed terrain tile: its nodes decoded.
pub struct Terrain {
    window: Window,
    /// `NODE_BYTES` a node, row-major.
    nodes: Vec<u8>,
    /// Canopy height (m) a node, row-major.
    canopy_m: Vec<u8>,
    /// Web Mercator y (z12 tile units) of every node row: a sample finds its rows without a
    /// transcendental function. Between two rows 31 m apart, latitude is linear in y to within
    /// 1e-6 of the row spacing (0.03 mm).
    row_mercator_y: Vec<f64>,
}

impl Terrain {
    pub fn parse(bytes: &[u8]) -> Result<Self, FormatError> {
        if bytes.len() < HEADER_BYTES || &bytes[..8] != MAGIC {
            return Err(FormatError("terrain: bad magic"));
        }
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let window = Window {
            north_node: word(8) as i32,
            west_node: word(12) as i32,
            rows: word(16),
            columns: word(20),
        };
        if !(1..=MAX_WINDOW_NODES).contains(&window.rows)
            || !(1..=MAX_WINDOW_NODES).contains(&window.columns)
        {
            return Err(FormatError("terrain: a window no tile has"));
        }
        let (n, columns) = (window.node_count(), window.columns as usize);
        let planes = zstd::bulk::decompress(&bytes[HEADER_BYTES..], PLANES * n)
            .map_err(|_| FormatError("terrain: the frame does not decode"))?;
        if planes.len() != PLANES * n {
            return Err(FormatError("terrain: the frame does not match the window"));
        }
        let (low, rest) = planes.split_at(n);
        let (high, rest) = rest.split_at(n);
        let (impervious, forest) = (&rest[..n], &rest[n..2 * n]);
        let mut nodes = vec![0u8; NODE_BYTES * n];
        unpredict(low, high, columns, |at, height| {
            let node = &mut nodes[NODE_BYTES * at..NODE_BYTES * (at + 1)];
            node[..2].copy_from_slice(&height.to_le_bytes());
            (node[2], node[3]) = (impervious[at], forest[at]);
        });
        let row_mercator_y = (0..window.rows)
            .map(|row| {
                let lat = f64::from(window.north_node - row as i32) / f64::from(NODES_PER_DEGREE);
                Mercator::from_degrees(lat, 0.0).y
            })
            .collect();
        Ok(Terrain {
            window,
            nodes,
            canopy_m: planes[4 * n..].to_vec(),
            row_mercator_y,
        })
    }

    /// The decoded nodes, `NODE_BYTES` each, row-major: what the GPU painter uploads.
    pub fn node_bytes(&self) -> &[u8] {
        &self.nodes
    }

    /// The crowns' height of every node (m), row-major: what the GPU painter uploads beside them.
    pub fn canopy_bytes(&self) -> &[u8] {
        &self.canopy_m
    }

    pub fn window(&self) -> Window {
        self.window
    }

    pub fn node(&self, row: u32, column: u32) -> Node {
        let index = row as usize * self.window.columns as usize + column as usize;
        let record = &self.nodes[NODE_BYTES * index..NODE_BYTES * (index + 1)];
        Node {
            height_code: u16::from_le_bytes([record[0], record[1]]),
            impervious_percent: record[2],
            forest_percent: record[3],
            canopy_m: self.canopy_m[index],
        }
    }

    /// Where a point falls among the window's nodes, `None` outside the window: rows found on
    /// Mercator y, so a row's fraction is linear in y between two rows (as the walk's).
    #[inline]
    pub fn locate(&self, position: Mercator) -> Option<NodePosition> {
        let column_position = self.window.column_of(position.x);
        // A point on the window's west edge may land a rounding error outside it.
        let column_position = if column_position > -1e-6 {
            column_position.max(0.0)
        } else {
            column_position
        };
        let rows = &self.row_mercator_y;
        if position.y < rows[0] - 1e-9
            || column_position < 0.0
            || column_position >= f64::from(self.window.columns)
        {
            return None;
        }
        let col_u = column_position as u32;
        let column_fraction = column_position - f64::from(col_u);
        let spacing = (rows[rows.len() - 1] - rows[0]) / (rows.len() - 1).max(1) as f64;
        let mut row = (((position.y - rows[0]) / spacing) as isize)
            .clamp(0, rows.len() as isize - 1) as usize;
        while row > 0 && position.y < rows[row] {
            row -= 1;
        }
        while row + 1 < rows.len() && position.y >= rows[row + 1] {
            row += 1;
        }
        let row_fraction = if row + 1 < rows.len() {
            (position.y - rows[row]) / (rows[row + 1] - rows[row])
        } else {
            0.0
        };
        let (row, column) = (row as u32, col_u);
        if row + u32::from(row_fraction > 0.0) >= self.window.rows
            || column + u32::from(column_fraction > 0.0) >= self.window.columns
        {
            return None;
        }
        Some(NodePosition {
            row,
            row_fraction,
            column,
            column_fraction,
        })
    }

    /// The ground at a point, or `None` outside the window or where a needed node has no data:
    /// height and ground factor bilinear, forest cover from the nearest node.
    pub fn sample(&self, position: Mercator) -> Option<GroundSample> {
        self.sample_at(self.locate(position)?)
    }

    /// Returns `(next_row, next_column)` when both base and upper corner indices lie in the window.
    #[inline]
    fn cell_bounds(&self, at: NodePosition) -> Option<(u32, u32)> {
        if at.row >= self.window.rows || at.column >= self.window.columns {
            return None;
        }
        let next_row = at.row + u32::from(at.row_fraction > 0.0);
        let next_column = at.column + u32::from(at.column_fraction > 0.0);
        (next_row < self.window.rows && next_column < self.window.columns)
            .then_some((next_row, next_column))
    }

    /// The ground at a place among the nodes, as [`Terrain::sample`]; `None` outside the window. A
    /// fraction of exactly one half takes the trees of the node south or east of it: the fine
    /// walk's vertices on every sixth line lie there, and their place comes exact from its
    /// indices, so the CPU and the card take the same node.
    #[inline]
    pub fn sample_at(&self, at: NodePosition) -> Option<GroundSample> {
        let (next_row, next_column) = self.cell_bounds(at)?;
        let NodePosition {
            row,
            row_fraction,
            column,
            column_fraction,
        } = at;
        let corners = [
            self.node(row, column),
            self.node(row, next_column),
            self.node(next_row, column),
            self.node(next_row, next_column),
        ];
        let nearest =
            corners[usize::from(row_fraction >= 0.5) * 2 + usize::from(column_fraction >= 0.5)];
        if nearest.forest_percent > PERCENT_MAX
            || corners.iter().any(|node| {
                node.height_code == HEIGHT_MISSING || node.impervious_percent > PERCENT_MAX
            })
        {
            return None;
        }
        let weights = [
            (1.0 - row_fraction) * (1.0 - column_fraction),
            (1.0 - row_fraction) * column_fraction,
            row_fraction * (1.0 - column_fraction),
            row_fraction * column_fraction,
        ];
        let (mut height, mut impervious) = (0.0, 0.0);
        for (node, weight) in corners.iter().zip(weights) {
            height += weight * height_m_of_code(node.height_code);
            impervious += weight * f64::from(node.impervious_percent);
        }
        Some(GroundSample {
            height_m: height,
            ground_factor: 1.0 - impervious / 100.0,
            forest_cover: f64::from(nearest.forest_percent) / 100.0,
            canopy_m: f64::from(nearest.canopy_m),
        })
    }

    /// Bilinear height (m) at `at`, bit-identical to `sample_at(at).map(|s| s.height_m)`.
    #[inline]
    pub fn height_m_at(&self, at: NodePosition) -> Option<f64> {
        let (r1, c1) = self.cell_bounds(at)?;
        let (r0, c0, rf, cf) = (at.row, at.column, at.row_fraction, at.column_fraction);
        let cols = self.window.columns as usize;
        let rec = |r: u32, c: u32| &self.nodes[NODE_BYTES * (r as usize * cols + c as usize)..];
        let cs = [rec(r0, c0), rec(r0, c1), rec(r1, c0), rec(r1, c1)];
        let near = cs[usize::from(rf >= 0.5) * 2 + usize::from(cf >= 0.5)];
        let code = |n: &[u8]| u16::from_le_bytes([n[0], n[1]]);
        if near[3] > PERCENT_MAX
            || cs
                .iter()
                .any(|n| code(n) == HEIGHT_MISSING || n[2] > PERCENT_MAX)
        {
            return None;
        }
        let (w0, w1) = (1.0 - rf, 1.0 - cf);
        let ws = [w0 * w1, w0 * cf, rf * w1, rf * cf];
        let mut h = 0.0;
        for (n, w) in cs.iter().zip(ws) {
            h += w * height_m_of_code(code(n));
        }
        Some(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prague_tile_window_brackets_the_tile() {
        let tile = TileId::containing(Mercator::from_degrees(50.07553, 14.43781));
        let window = Window::of_tile(tile);
        assert!(
            (204..=207).contains(&window.rows) && (318..=320).contains(&window.columns),
            "{window:?}"
        );
        let (north, west) = tile.to_mercator([-16_384, -16_384]).to_degrees();
        assert!(
            f64::from(window.north_node) >= north * 3600.0
                && f64::from(window.west_node) <= west * 3600.0
        );
    }

    /// A point just west of -180 degrees lies in the easternmost tile's window, a point at the
    /// square's own side of the antimeridian in the westernmost's (Fiji's squares read both).
    #[test]
    fn columns_wrap_across_the_antimeridian() {
        let (west, east) = (
            Window::of_tile(TileId { x: 0, y: 2241 }),
            Window::of_tile(TileId { x: 4095, y: 2241 }),
        );
        let world = f64::from(TILES_PER_AXIS);
        let just_west = -0.001;
        let column = east.column_of(just_west);
        assert!((0.0..f64::from(east.columns)).contains(&column), "{column}");
        assert!((east.column_of(world + just_west) - column).abs() < 1e-6);
        assert!((0.0..f64::from(west.columns)).contains(&west.column_of(0.001)));
        assert!((west.column_of(0.001) - west.column_of(world + 0.001)).abs() < 1e-6);
    }

    #[test]
    fn neighbours_share_their_seam_nodes() {
        let tile = TileId { x: 2212, y: 1387 };
        let (here, east, south) = (
            Window::of_tile(tile),
            Window::of_tile(TileId { x: 2213, ..tile }),
            Window::of_tile(TileId { y: 1388, ..tile }),
        );
        assert!(here.west_node + here.columns as i32 > east.west_node);
        assert!(here.north_node - (here.rows as i32) < south.north_node);
    }

    /// Every node comes back as written: random heights (steep jumps, the no-data code and the
    /// u16 ends wrap the prediction), percents and canopies on an odd window.
    #[test]
    fn a_tile_decodes_to_the_nodes_it_was_encoded_from() {
        let window = Window {
            north_node: 181_042,
            west_node: 50_625,
            rows: 37,
            columns: 53,
        };
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let nodes: Vec<Node> = (0..window.node_count())
            .map(|at| Node {
                height_code: match next() % 7 {
                    0 => HEIGHT_MISSING,
                    1 => 0,
                    2 => (next() % 65_536) as u16,
                    _ => 2_500 + (at as u16 % 53) * 3 + (next() % 5) as u16,
                },
                impervious_percent: (next() % 101) as u8,
                forest_percent: (next() % 102) as u8,
                canopy_m: (next() % 61) as u8,
            })
            .collect();
        let terrain = Terrain::parse(&encode(window, &nodes)).unwrap();
        assert_eq!(terrain.window(), window);
        for (at, node) in nodes.iter().enumerate() {
            let (row, column) = ((at as u32) / window.columns, (at as u32) % window.columns);
            assert_eq!(terrain.node(row, column), *node, "node {at}");
        }
    }

    #[test]
    fn samples_interpolate_heights_and_refuse_missing_nodes() {
        let window = Window {
            north_node: 180_001,
            west_node: 50_000,
            rows: 2,
            columns: 2,
        };
        let node = |metres: f64, impervious: u8, forest: u8| Node {
            height_code: ((metres + 500.0) * 5.0) as u16,
            impervious_percent: impervious,
            forest_percent: forest,
            canopy_m: forest / 4,
        };
        let nodes = [
            node(100.0, 0, 0),
            node(110.0, 100, 0),
            node(120.0, 0, 80),
            node(130.0, 100, 80),
        ];
        let bytes = encode(window, &nodes);
        let terrain = Terrain::parse(&bytes).unwrap();
        let at = |lat_nodes: f64, lon_nodes: f64| {
            Mercator::from_degrees(lat_nodes / 3600.0, lon_nodes / 3600.0)
        };
        let sample = terrain.sample(at(180_000.5, 50_000.5)).unwrap();
        assert!(
            (sample.height_m - 115.0).abs() < 1e-4 && (sample.ground_factor - 0.5).abs() < 1e-5
        );
        let north_west = terrain.sample(at(180_001.0, 50_000.0)).unwrap();
        assert!((north_west.height_m - 100.0).abs() < 1e-4 && north_west.forest_cover == 0.0);
        assert_eq!(terrain.sample(at(180_000.5, 50_001.5)), None);
        assert_eq!(terrain.sample(at(180_001.5, 50_000.5)), None);
        let mut missing = nodes;
        missing[3].height_code = HEIGHT_MISSING;
        assert_eq!(
            Terrain::parse(&encode(window, &missing))
                .unwrap()
                .sample(at(180_000.5, 50_000.5)),
            None
        );
        assert!(Terrain::parse(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn column_of_matches_rem_euclid_at_half_and_rejects_eastern_missing_forest() {
        let w = Window {
            north_node: 180_001,
            west_node: -331_594,
            rows: 2,
            columns: 2,
        };
        let (x, world) = (1_000.000_790_123_456_6_f64, 1_296_000.0);
        let raw = x * world / f64::from(TILES_PER_AXIS) - world / 2.0 - f64::from(w.west_node);
        let ref_col = (raw + world / 2.0).rem_euclid(world) - world / 2.0;
        assert_eq!(w.column_of(x).to_bits(), ref_col.to_bits());
        assert_eq!(w.column_of(x), 0.5);
        let mut ns = [Node {
            height_code: 3_000,
            impervious_percent: 25,
            forest_percent: 40,
            canopy_m: 8,
        }; 4];
        let pos = Mercator {
            x,
            y: Mercator::from_degrees(180_000.75 / 3600.0, 0.0).y,
        };
        let parse = |ns: &[Node]| Terrain::parse(&encode(w, ns)).unwrap();
        let ok = parse(&ns);
        let place = ok.locate(pos).unwrap();
        assert!(ok.sample(pos).is_some() && ok.height_m_at(place).is_some());
        ns[1].forest_percent = 255;
        let bad = parse(&ns);
        assert_eq!(bad.sample(pos), None);
        assert_eq!(bad.height_m_at(place), None);
        for oob in [
            NodePosition {
                row: u32::MAX,
                row_fraction: 0.5,
                column: 0,
                column_fraction: 0.0,
            },
            NodePosition {
                row: 0,
                row_fraction: 0.0,
                column: u32::MAX,
                column_fraction: 0.5,
            },
        ] {
            assert_eq!(ok.sample_at(oob), None);
            assert_eq!(ok.height_m_at(oob), None);
        }
    }
}
