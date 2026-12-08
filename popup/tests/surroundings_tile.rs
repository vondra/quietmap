//! The surroundings layer's tile against the click: outdoor pixels, a courtyard, a building that
//! lies in four tiles, the edge of the paint, a building across the date line, a zoom under the
//! painted one, and the stream the binary writes.

mod common;

use common::{TILE, ring_box, step, temp_release, write_pmtiles_v3};
use popup::answer::{Options, answer};
use popup::release::Release;
use popup::surroundings::SurroundingsArchives;
use popup::surroundings::tile::{TileRequest, cells};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tiles::Kind;
use tiles::geo::{Mercator, TileId};
use tiles::hm3::{
    Metric, NO_LEVEL, TILE_PX, TOTAL_LAYER, decode_metric_tile, encode_metric_tile_fast,
    lden_energy_cell, sone_cell,
};
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::pmtiles::zxy_to_tile_id;
use tiles::square::write_tiles;

const SIDE: i64 = TILE_PX as i64;

/// A painted cell that differs from its neighbours, so a ring moved by a pixel changes the mean.
fn painted(metric: Metric, px: i64, py: i64) -> u8 {
    match metric {
        Metric::Nden => (90 + (px / 7 + py / 11) % 70) as u8,
        Metric::Lden => (80 + (px / 5 + py / 13) % 80) as u8,
    }
}

fn residential(footprint_id: u64, kind: OutlineKind, vertices: Vec<[i16; 2]>) -> Outline {
    Outline {
        footprint_id,
        kind,
        envelope: EnvelopeClass::Residential,
        height_m: 14.0,
        vertices,
    }
}

/// A release's painted tiles of both quantities and the layer's tiles drawn from them so far, by
/// quantity (whether Lden), zoom and place.
struct Painted {
    root: PathBuf,
    release: Release,
    archives: SurroundingsArchives,
    drawn: HashMap<(bool, u8, u32, u32), Option<Vec<u8>>>,
}

impl Painted {
    /// Archives of the painted-zoom tiles `tiles`, and of `extra` tiles of other zooms.
    fn new(
        name: &str,
        obstacles: &[(TileId, Vec<Outline>)],
        tiles: &[(u32, u32)],
        extra: &[(u8, u32, u32, Vec<u8>)],
    ) -> Self {
        let (root, release) = temp_release(name);
        let encoded: Vec<_> = (obstacles
            .iter()
            .map(|(tile, outlines)| (*tile, encode_obstacles(outlines))))
        .collect();
        write_tiles(&release.year_root, Kind::Obstacles, &encoded).unwrap();
        let archive_of = |metric: Metric| {
            let mut entries = Vec::new();
            for &(tx, ty) in tiles {
                let grid: Vec<u8> = (0..SIDE * SIDE)
                    .map(|at| {
                        painted(
                            metric,
                            i64::from(tx) * SIDE + at % SIDE,
                            i64::from(ty) * SIDE + at / SIDE,
                        )
                    })
                    .collect();
                let stream = encode_metric_tile_fast(&grid, TOTAL_LAYER, metric).unwrap();
                entries.push((zxy_to_tile_id(13, tx, ty).unwrap(), stream));
            }
            for (z, x, y, grid) in extra {
                let stream = encode_metric_tile_fast(grid, TOTAL_LAYER, metric).unwrap();
                entries.push((zxy_to_tile_id(*z, *x, *y).unwrap(), stream));
            }
            let path = root.join(format!("{}.b1.pmtiles", metric.archive_layer("total")));
            write_pmtiles_v3(&path, entries);
            path
        };
        let archives = SurroundingsArchives {
            zoom: 13,
            nden: archive_of(Metric::Nden),
            lden: Some(archive_of(Metric::Lden)),
        };
        Painted {
            root,
            release,
            archives,
            drawn: HashMap::new(),
        }
    }

    fn archive(&self, metric: Metric) -> &Path {
        match metric {
            Metric::Nden => &self.archives.nden,
            Metric::Lden => self.archives.lden.as_deref().unwrap(),
        }
    }

    fn tile(&mut self, metric: Metric, zoom: u8, x: u32, y: u32) -> Option<&Vec<u8>> {
        let request = TileRequest {
            archive: self.archive(metric),
            metric,
            zoom,
            x,
            y,
        };
        let drawn = cells(&self.release.year_root, &request).unwrap();
        (self
            .drawn
            .entry((metric == Metric::Lden, zoom, x, y))
            .or_insert(drawn))
        .as_ref()
    }

    /// The layer's cell at a painted pixel (x not wrapped).
    fn layer(&mut self, metric: Metric, [px, py]: [i64; 2]) -> u8 {
        let px = px.rem_euclid(SIDE << 13);
        let key = (
            metric == Metric::Lden,
            13,
            (px / SIDE) as u32,
            (py / SIDE) as u32,
        );
        if !self.drawn.contains_key(&key) {
            self.tile(metric, key.1, key.2, key.3);
        }
        let tile = self.drawn[&key].as_ref().expect("a painted tile");
        tile[(py % SIDE * SIDE + px % SIDE) as usize]
    }

    /// The click's surroundings at a painted pixel's centre as the layer's cell, and whether the
    /// click lands in a building.
    fn click(&self, metric: Metric, [px, py]: [i64; 2]) -> (bool, u8) {
        let to_z12 = 1.0 / (2 * SIDE) as f64;
        let (lat, lon) = Mercator {
            x: (px.rem_euclid(SIDE << 13) as f64 + 0.5) * to_z12,
            y: (py as f64 + 0.5) * to_z12,
        }
        .to_degrees();
        let options = Options {
            exact: false,
            source: Vec::new(),
            piece: None,
            surroundings: Some(self.archives.clone()),
            address: false,
        };
        let mut last = None;
        answer(&self.release, lat, lon, &options, &mut |update| {
            last = Some((update.building.is_some(), update.surroundings));
            Ok(())
        })
        .unwrap();
        let (in_building, surroundings) = last.expect("final update");
        let cell = match metric {
            Metric::Nden => surroundings.and_then(|s| s.nden_sone).map(sone_cell),
            Metric::Lden => surroundings
                .and_then(|s| s.lden_energy)
                .map(|energy| lden_energy_cell(energy).unwrap()),
        };
        (in_building, cell.unwrap_or(NO_LEVEL))
    }
}

#[test]
fn a_tile_shows_at_each_pixel_the_surroundings_its_click_answers() {
    // A building around the square's centre, in all four of its tiles, with a courtyard there.
    let outlines = vec![
        residential(
            300,
            OutlineKind::Exterior,
            ring_box(-30.0, -30.0, 30.0, 30.0),
        ),
        residential(300, OutlineKind::Hole, ring_box(-12.0, -12.0, 12.0, 12.0)),
        residential(
            301,
            OutlineKind::Exterior,
            ring_box(45.0, -60.0, 130.0, 60.0),
        ),
    ];
    let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| (TILE.x * 2 + dx, TILE.y * 2 + dy));
    // A zoom whose pixel is wider than 200 m: its surroundings are the cell itself.
    let wide: Vec<u8> = (0..SIDE * SIDE).map(|at| (at % 200) as u8).collect();
    let mut painted = Painted::new(
        "surroundings-tile",
        &[(TILE, outlines)],
        &four,
        &[(6, TILE.x >> 6, TILE.y >> 6, wide.clone())],
    );
    // The painted pixel whose north-west corner is the square's centre, where its four tiles meet.
    let [x, y] = [
        (i64::from(TILE.x) * 2 + 1) * SIDE,
        (i64::from(TILE.y) * 2 + 1) * SIDE,
    ];
    // Outdoors far from the buildings and beside them, the courtyard (outdoors by the click's
    // rule), 120 m from the edge of the paint, and its corner, where three quarters of the rings
    // are not painted and neither the click nor the layer has surroundings.
    let outdoors = [
        [x + 200, y + 300],
        [x - 9, y + 2],
        [x, y],
        [x - SIDE + 20, y - 100],
        [x - SIDE + 1, y - SIDE + 1],
    ];
    // The building's pixels in each of the four tiles, and one of its neighbour.
    let indoors = [
        [x + 3, y + 3],
        [x - 4, y + 3],
        [x + 3, y - 4],
        [x - 4, y - 4],
        [x + 12, y],
    ];
    for metric in [Metric::Nden, Metric::Lden] {
        let pixels =
            (outdoors.iter().map(|p| (*p, false))).chain(indoors.iter().map(|p| (*p, true)));
        for (pixel, expect_building) in pixels {
            let (in_building, cell) = painted.click(metric, pixel);
            assert_eq!(in_building, expect_building, "{metric:?} {pixel:?}");
            assert_eq!(painted.layer(metric, pixel), cell, "{metric:?} {pixel:?}");
        }
        assert_eq!(painted.layer(metric, outdoors[4]), NO_LEVEL);
        assert_ne!(painted.layer(metric, outdoors[3]), NO_LEVEL);
        // One building, one number, whichever tile shows it.
        let building = painted.layer(metric, indoors[0]);
        assert!(
            indoors[..4]
                .iter()
                .all(|&pixel| painted.layer(metric, pixel) == building),
            "{metric:?}"
        );
    }
    assert_eq!(
        painted.tile(Metric::Nden, 6, TILE.x >> 6, TILE.y >> 6),
        Some(&wide)
    );
    assert_eq!(
        painted.tile(Metric::Nden, 13, TILE.x * 2 + 9, TILE.y * 2),
        None
    );

    // The binary writes the tile as the heatmap's stream of the total in the quantity.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qm-popup"))
        .args([
            "surroundings-tile",
            "--prepared",
            painted.root.to_str().unwrap(),
            "--year",
            "2026",
        ])
        .args([
            "--archive",
            painted.archive(Metric::Lden).to_str().unwrap(),
            "--metric",
            "lden",
            "--z",
            "13",
        ])
        .args([
            "--x",
            &(TILE.x * 2).to_string(),
            "--y",
            &(TILE.y * 2).to_string(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stream = decode_metric_tile(&out.stdout, TOTAL_LAYER, Metric::Lden).ok();
    assert_eq!(
        stream.as_ref(),
        painted.tile(Metric::Lden, 13, TILE.x * 2, TILE.y * 2)
    );
    std::fs::remove_dir_all(&painted.root).unwrap();
}

/// A building across the date line: its anchor lies in the world's first column of tiles, and the
/// last column's tile shows it the same number.
#[test]
fn a_building_across_the_date_line_is_one_number_on_both_sides() {
    let (west, east) = (TileId { x: 4095, y: TILE.y }, TileId { x: 0, y: TILE.y });
    // The same 60 m square in each square's own steps: the line is the squares' common edge.
    let square = |line: i16| {
        let half = step(30.0);
        let (x0, x1) = (line - half, line + half);
        vec![[x0, half], [x1, half], [x1, -half], [x0, -half], [x0, half]]
    };
    let obstacles = [
        (
            west,
            vec![residential(400, OutlineKind::Exterior, square(16384))],
        ),
        (
            east,
            vec![residential(400, OutlineKind::Exterior, square(-16384))],
        ),
    ];
    let row = TILE.y * 2;
    let four = [(8191, row), (8191, row + 1), (0, row), (0, row + 1)];
    let mut painted = Painted::new("surroundings-date-line", &obstacles, &four, &[]);
    let (line, y) = (SIDE << 13, (i64::from(TILE.y) * 2 + 1) * SIDE);
    let indoors = [
        [line - 3, y - 3],
        [line - 3, y + 2],
        [line + 2, y - 3],
        [line + 2, y + 2],
    ];
    for metric in [Metric::Nden, Metric::Lden] {
        for pixel in indoors {
            assert_eq!(
                painted.click(metric, pixel),
                (true, painted.layer(metric, pixel)),
                "{metric:?} {pixel:?}"
            );
        }
        assert_ne!(painted.layer(metric, indoors[0]), NO_LEVEL);
        assert_eq!(
            painted.layer(metric, [line + 40, y + 40]),
            painted.click(metric, [line + 40, y + 40]).1
        );
        assert_eq!(
            painted.layer(metric, [line - 40, y + 40]),
            painted.click(metric, [line - 40, y + 40]).1
        );
    }
    std::fs::remove_dir_all(&painted.root).unwrap();
}
