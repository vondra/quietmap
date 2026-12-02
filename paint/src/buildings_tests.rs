//! A building's level: the mean of its façades by wall length, and a home without its own plant.

use super::*;
use crate::paint::{Grid, corners_of};
use crate::square::Files;
use physics::bands::{BANDS, PERIODS};
use physics::weather::{COLUMNS, ROWS, WeatherNode, WeatherTable, encode as encode_weather};
use popup::release::Release;
use tiles::Kind;
use tiles::geo::TileId;
use tiles::sources::{Attribute, Layer, Piece, encode as encode_sources};
use tiles::square::write_tiles;

/// A building reads the mean of its walls by their length, layer by layer and sone by sone: a
/// short loud wall counts by its length, not as the building's level. Each part of one input
/// record fills only its own pixels, and a part without a receiver keeps none.
#[test]
fn a_building_reads_the_mean_of_its_facades_by_wall_length() {
    let road = Layer::Road as usize;
    let mut loud = [0.0; LAYERS];
    loud[road] = 1000.0;
    let mut quiet = [0.0; LAYERS];
    quiet[road] = 10.0;
    quiet[Layer::Aircraft as usize] = 40.0;
    let levels = mean_by_wall_length(vec![
        ((0, 5.0), (loud, [8.0; LAYERS + 1])),
        ((3, 2.0), (quiet, [4.0; LAYERS + 1])),
        ((0, 15.0), (quiet, [1.0; LAYERS + 1])),
    ]);
    let mut mean = [0.0; LAYERS];
    mean[road] = (5.0 * 1000.0 + 15.0 * 10.0) / 20.0;
    mean[Layer::Aircraft as usize] = 15.0 * 40.0 / 20.0;
    let level = (mean, [(5.0 * 8.0 + 15.0 * 1.0) / 20.0; LAYERS + 1]);
    assert_eq!(levels[&0], level);
    assert_eq!(levels[&3], (quiet, [4.0; LAYERS + 1]));
    assert!(!levels.contains_key(&1));
    let part = |pixels| BuildingPixels {
        footprint: Footprint {
            id: 7,
            height_m: 10.0,
            envelope: tiles::obstacles::EnvelopeClass::Residential,
            rings: Vec::new(),
        },
        pixels,
    };
    let mut pixels: Vec<Option<Painted>> = vec![None; 6];
    fill_buildings(&mut pixels, vec![part(vec![1, 2]), part(vec![4])], &levels);
    assert_eq!(pixels, [None, Some(level), Some(level), None, None, None]);
}

/// A house of 28 by 38 m on the map: each 28 m wall's six receivers stay in pairs, three
/// standing for them, and each 38 m wall's eight widen to groups of three, three and two.
/// Groups of four alone left two on a 28 m wall, and of Bamako's small houses 93.0 % within
/// 1 phon of the click against 96.3 %; pairs alone would keep four on a 38 m wall.
#[test]
fn a_houses_short_walls_keep_their_receivers_in_pairs_and_its_longer_walls_widen() {
    use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};

    let tile = TileId { x: 2212, y: 1387 };
    // A step is 0.19 m there.
    let house = Outline {
        footprint_id: 42,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 6.0,
        vertices: vec![[-73, -100], [73, -100], [73, 100], [-73, 100], [-73, -100]],
    };
    let root = tempfile::tempdir().unwrap();
    let year = root.path().join("2026");
    std::fs::create_dir(&year).unwrap();
    let weather_bytes = encode_weather(&vec![WeatherNode::default(); ROWS * COLUMNS]);
    std::fs::write(year.join("weather"), &weather_bytes).unwrap();
    tiles::mark_year_complete(&year, br#"{"year":"2026","as_of":"2027-01-01"}"#, "test").unwrap();
    let obstacles = encode_obstacles(std::slice::from_ref(&house));
    write_tiles(&year, Kind::Obstacles, &[(tile, obstacles)]).unwrap();
    let weather = WeatherTable::parse(&weather_bytes).unwrap();
    let files = Files::read(&Release::open(root.path(), "2026").unwrap(), tile).unwrap();
    let square = Square::new(&weather, tile, &files).unwrap();
    let footprint = (square.obstacles.enclosing_building([0.0, 0.0]).unwrap()).unwrap();
    let of_the_click = square.obstacles.facade_receivers(&footprint).unwrap();
    assert_eq!(of_the_click.len(), 6 + 8 + 6 + 8);
    let building = BuildingPixels {
        footprint,
        pixels: Vec::new(),
    };
    let on_the_map = facade_points(&square, 64, &[building]).unwrap();
    assert_eq!(on_the_map.len(), 3 + 3 + 3 + 3);
    let wall_on_the_map: f64 = on_the_map.iter().map(|point| point.wall_m).sum();
    let wall_of_the_click: f64 = of_the_click.iter().map(|receiver| receiver.segment_m).sum();
    assert!((wall_on_the_map - wall_of_the_click).abs() < 1e-9);
}

/// Differential test: an elongated rural home with a strong own `residential_house` plant at its
/// centroid and a road facing its short east wall paints identical building pixels (Lden and Nden)
/// to the same square with the home's own source deleted, while outdoor pixels beside the house
/// still hear the house's plant.
#[test]
fn home_pixels_match_a_tile_with_own_home_plant_removed() {
    use crate::paint::paint_pixels;
    use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};

    let tile = TileId { x: 2212, y: 1387 };
    let grid = Grid {
        pixels: 64,
        block: 8,
        hum_spacing: 16,
    };
    let weather_bytes = encode_weather(&vec![WeatherNode::default(); ROWS * COLUMNS]);
    let weather = WeatherTable::parse(&weather_bytes).unwrap();
    // Elongated east-west home (~460 m x 135 m at 50 deg N) spanning multiple 64x64 grid pixels
    // so the centroid plant is much closer to the long north/south walls than the short east wall.
    let outline = Outline {
        footprint_id: 42,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 12.0,
        vertices: vec![
            [-1200, -350],
            [1200, -350],
            [1200, 350],
            [-1200, 350],
            [-1200, -350],
        ],
    };
    let road = Attribute {
        layer: Layer::Road,
        height_m: 0.05,
        ground_percent: 0,
        platform_half_width_m: 5.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: 1,
        emission: [[66.0; BANDS]; PERIODS],
        display: vec![serde_json::json!("east lane")],
    };
    let own_home = Attribute {
        layer: Layer::Building,
        height_m: 4.0,
        ground_percent: 50,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 42,
        group_key: 2,
        emission: [[88.0; BANDS]; PERIODS],
        display: vec![
            serde_json::json!(""),
            serde_json::json!("residential_house"),
        ],
    };
    let road_piece = Piece {
        ends: [[2200, -1500], [2200, 1500]],
        attribute: 0,
    };
    let home_piece = Piece {
        ends: [[0, 0]; 2],
        attribute: 1,
    };

    let paint_case = |include_own: bool| {
        let root = tempfile::tempdir().unwrap();
        let year = root.path().join("2026");
        std::fs::create_dir(&year).unwrap();
        std::fs::write(year.join("weather"), &weather_bytes).unwrap();
        tiles::mark_year_complete(&year, br#"{"year":"2026","as_of":"2027-01-01"}"#, "test")
            .unwrap();
        write_tiles(
            &year,
            Kind::Obstacles,
            &[(tile, encode_obstacles(std::slice::from_ref(&outline)))],
        )
        .unwrap();
        let sources = if include_own {
            encode_sources(
                &[road_piece, home_piece],
                &[road.clone(), own_home.clone()],
                &[],
            )
        } else {
            encode_sources(&[road_piece], std::slice::from_ref(&road), &[])
        };
        write_tiles(&year, Kind::Sources, &[(tile, sources)]).unwrap();
        let release = Release::open(root.path(), "2026").unwrap();
        let files = Files::read(&release, tile).unwrap();
        let square = Square::new(&weather, tile, &files).unwrap();
        let corners = corners_of(&square, grid, None).unwrap().unwrap();
        let painted = paint_pixels(&square, grid, None, corners).unwrap();
        let indoor_at = 32 * grid.pixels + 32;
        assert_eq!(
            square
                .obstacles
                .enclosing_building_id(metres_at(&square, grid.pixels, 32.5, 32.5))
                .unwrap(),
            Some(42)
        );
        let outdoor_north = 30 * grid.pixels + 32;
        assert_eq!(
            square
                .obstacles
                .enclosing_building_id(metres_at(&square, grid.pixels, 32.5, 30.5))
                .unwrap(),
            None
        );
        (
            painted.lden[indoor_at],
            painted.nden[indoor_at],
            painted.lden[outdoor_north],
        )
    };

    let (with_lden, with_nden, out_with) = paint_case(true);
    let (without_lden, without_nden, out_without) = paint_case(false);
    // Building pixels match the source-deleted reference identically in both Lden and Nden.
    assert_eq!(with_lden, without_lden, "building Lden drifted");
    assert_eq!(with_nden, without_nden, "building Nden drifted");
    assert_eq!(with_lden[Layer::Building as usize], crate::levels::SILENCE);
    assert!(with_lden[Layer::Road as usize] < crate::levels::SILENCE);
    // Outdoor pixel north of the house still hears the house's plant.
    assert!(out_with[Layer::Building as usize] < crate::levels::SILENCE);
    assert_eq!(
        out_without[Layer::Building as usize],
        crate::levels::SILENCE
    );
}

/// A large multi-cell home spanning beyond a façade block's 3x3 neighbourhood (where a distant own
/// cell would otherwise remain in `left_out`) with a non-zero `exclusion_radius_m` next to a shop
/// matches deleting the home's own sources: no distant cell leaks back via `left_out`, and the
/// shop beside it is still heard.
#[test]
fn large_multi_cell_home_does_not_leak_via_left_out() {
    use crate::paint::paint_pixels;
    use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};

    let tile = TileId { x: 2212, y: 1387 };
    let grid = Grid {
        pixels: 64,
        block: 4,
        hum_spacing: 16,
    };
    let weather_bytes = encode_weather(&vec![
        WeatherNode {
            percent: [[50u8; physics::weather::SECTORS]; PERIODS],
            ..WeatherNode::default()
        };
        ROWS * COLUMNS
    ]);
    let weather = WeatherTable::parse(&weather_bytes).unwrap();
    // On a 64x64 grid with block=4, 1 block = 2048 steps (~385 m). A building spanning x in
    // [-10_000, +10_000] covers ~10 blocks horizontally, so cells at +9_500 lie outside the 3x3
    // block neighbourhood of the west façade at -10_000!
    let outline = Outline {
        footprint_id: 77,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 14.0,
        vertices: vec![
            [-10_000, -600],
            [10_000, -600],
            [10_000, 600],
            [-10_000, 600],
            [-10_000, -600],
        ],
    };
    // Neighbouring shop just west of the west façade (-10_800, 0).
    let shop = Attribute {
        layer: Layer::Building,
        height_m: 4.0,
        ground_percent: 50,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 78,
        group_key: 1,
        emission: [[74.0; BANDS]; PERIODS],
        display: vec![
            serde_json::json!("corner shop"),
            serde_json::json!("food_retail"),
        ],
    };
    // Home's own multi-cell plant with large exclusion_radius_m (20 m) and two cells: one near the
    // west façade and one far east (+9_500, >3 blocks away, loud at corners yet under 25 dB).
    let own_near = Attribute {
        layer: Layer::Building,
        height_m: 4.0,
        ground_percent: 50,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 20.0,
        footprint_id: 77,
        group_key: 2,
        emission: [[84.0; BANDS]; PERIODS],
        display: vec![
            serde_json::json!(""),
            serde_json::json!("residential_multi"),
        ],
    };
    let own_far = Attribute {
        layer: Layer::Building,
        height_m: 4.0,
        ground_percent: 50,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 20.0,
        footprint_id: 77,
        group_key: 2,
        emission: [[92.0; BANDS]; PERIODS],
        display: vec![
            serde_json::json!(""),
            serde_json::json!("residential_multi"),
        ],
    };
    let shop_piece = Piece {
        ends: [[-10_800, 0]; 2],
        attribute: 0,
    };
    let near_piece = Piece {
        ends: [[-9_500, 0]; 2],
        attribute: 1,
    };
    let far_piece = Piece {
        ends: [[9_500, 0]; 2],
        attribute: 2,
    };

    let paint_case = |include_own: bool| {
        let root = tempfile::tempdir().unwrap();
        let year = root.path().join("2026");
        std::fs::create_dir(&year).unwrap();
        std::fs::write(year.join("weather"), &weather_bytes).unwrap();
        tiles::mark_year_complete(&year, br#"{"year":"2026","as_of":"2027-01-01"}"#, "test")
            .unwrap();
        write_tiles(
            &year,
            Kind::Obstacles,
            &[(tile, encode_obstacles(std::slice::from_ref(&outline)))],
        )
        .unwrap();
        let sources = if include_own {
            encode_sources(
                &[shop_piece, near_piece, far_piece],
                &[shop.clone(), own_near.clone(), own_far.clone()],
                &[],
            )
        } else {
            encode_sources(&[shop_piece], std::slice::from_ref(&shop), &[])
        };
        write_tiles(&year, Kind::Sources, &[(tile, sources)]).unwrap();
        let release = Release::open(root.path(), "2026").unwrap();
        let files = Files::read(&release, tile).unwrap();
        let square = Square::new(&weather, tile, &files).unwrap();
        let corners = corners_of(&square, grid, None).unwrap().unwrap();
        let painted = paint_pixels(&square, grid, None, corners).unwrap();
        let indoor_at = 32 * grid.pixels + 32;
        (painted.lden[indoor_at], painted.nden[indoor_at])
    };

    let (with_lden, with_nden) = paint_case(true);
    let (without_lden, without_nden) = paint_case(false);
    // With its own sources the home's receivers take the exact path, without them their blocks':
    // the two differ by up to two cells in this mean over a 3.7 km wall; a leaked cell of the
    // home's plant (92 dB beside its east wall) would be tens of decibels.
    let within_two_cells = |with: [u8; LAYERS + 1], without: [u8; LAYERS + 1]| {
        (with.iter().zip(without)).all(|(&with, without)| with.abs_diff(without) <= 2)
    };
    assert!(
        within_two_cells(with_lden, without_lden),
        "large multi-cell home Lden drifted: {with_lden:?} {without_lden:?}"
    );
    assert!(
        within_two_cells(with_nden, without_nden),
        "large multi-cell home Nden drifted: {with_nden:?} {without_nden:?}"
    );
    assert!(with_lden[Layer::Building as usize] < crate::levels::SILENCE);
}

/// Regular façade receivers skip the second-pass deeper trace (`allow_deeper = false`), even when
/// their own wall strongly shadows far untraced sources in a way that would trigger deeper traces
/// if `allow_deeper` were `true`.
#[test]
fn regular_facades_skip_deeper_traces_when_wall_shadows_far_sources() {
    use crate::paint::metres_at;
    use std::sync::atomic::Ordering;
    use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};

    let tile = TileId { x: 2212, y: 1387 };
    let grid = Grid {
        pixels: 64,
        block: 8,
        hum_spacing: 16,
    };
    let weather_bytes = encode_weather(&vec![WeatherNode::default(); ROWS * COLUMNS]);
    let weather = WeatherTable::parse(&weather_bytes).unwrap();
    // Building centred in block (4, 4), well inside the square.
    let outline = Outline {
        footprint_id: 99,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 16.0,
        vertices: vec![
            [1_500, -1_500],
            [2_500, -1_500],
            [2_500, -2_500],
            [1_500, -2_500],
            [1_500, -1_500],
        ],
    };
    // Five equal far roads in the same eastern sector (>2 blocks away so outside the 3x3 block
    // neighbourhood): corners trace only 2 of the 5, leaving 60 % (<= 65 %) in `left_out`, so the
    // building's shadowed west wall sees a large transfer drop on that residual.
    let road = Attribute {
        layer: Layer::Road,
        height_m: 0.05,
        ground_percent: 0,
        platform_half_width_m: 5.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: 1,
        emission: [[84.0; BANDS]; PERIODS],
        display: vec![serde_json::json!("far east road")],
    };
    let pieces: Vec<Piece> = (0..5)
        .map(|k| Piece {
            ends: [[14_000 + k * 200, -2_200], [14_000 + k * 200, -1_800]],
            attribute: 0,
        })
        .collect();

    let root = tempfile::tempdir().unwrap();
    let year = root.path().join("2026");
    std::fs::create_dir(&year).unwrap();
    std::fs::write(year.join("weather"), &weather_bytes).unwrap();
    tiles::mark_year_complete(&year, br#"{"year":"2026","as_of":"2027-01-01"}"#, "test").unwrap();
    write_tiles(
        &year,
        Kind::Obstacles,
        &[(tile, encode_obstacles(std::slice::from_ref(&outline)))],
    )
    .unwrap();
    write_tiles(
        &year,
        Kind::Sources,
        &[(tile, encode_sources(&pieces, &[road], &[]))],
    )
    .unwrap();

    let release = Release::open(root.path(), "2026").unwrap();
    let files = Files::read(&release, tile).unwrap();
    let square = Square::new(&weather, tile, &files).unwrap();
    let corners = corners_of(&square, grid, None).unwrap().unwrap();
    let painter = PointPainter {
        square: &square,
        grid,
        batch: None,
        corners,
        pairs: Default::default(),
        points: Default::default(),
        deeper: Default::default(),
        sounds: Default::default(),
    };
    let n = grid.pixels;
    let indoor: Vec<(usize, u64)> = (0..n * n)
        .filter_map(|at| {
            let p = metres_at(&square, n, (at % n) as f64 + 0.5, (at / n) as f64 + 0.5);
            square
                .obstacles
                .enclosing_building_id(p)
                .unwrap()
                .map(|id| (at, id))
        })
        .collect();
    assert!(!indoor.is_empty());
    let buildings = building_pixels(&square, n, indoor);
    let fpoints = facade_points(&square, n, &buildings).unwrap();
    let work = prepare_facades(&painter, fpoints).unwrap();
    assert!(!work.blocks.is_empty() && work.exact.is_empty());
    let quiet = QuietBlocks::new(&painter).unwrap();
    // Save the façade block + points to also verify `allow_deeper = true` would trigger deeper.
    let probe_blocks: Vec<_> = work
        .blocks
        .iter()
        .map(|&(at, _)| quiet.block(&painter, &mut Vec::new(), at))
        .collect();
    let probe_places: Vec<(usize, usize)> = work
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(slot, (_, range))| range.clone().map(move |k| (slot, k)))
        .map(|(slot, k)| (slot, work.pixels[k]))
        .collect();
    let probe_points = work.points.clone();

    painter.deeper.store(0, Ordering::Relaxed);
    let levels = building_levels(&painter, &quiet, work).unwrap();
    assert!(!levels.is_empty());
    assert_eq!(
        painter.deeper.load(Ordering::Relaxed),
        0,
        "regular façades must not run deeper passes"
    );

    // Non-vacuous check: with allow_deeper = true on the exact same façade receivers, the
    // shadowed west wall triggers deeper traces.
    painter
        .paint_beside(
            &probe_blocks,
            &probe_points,
            &probe_places,
            &|_, _| None,
            None,
            true,
        )
        .unwrap();
    assert!(
        painter.deeper.load(Ordering::Relaxed) > 0,
        "test setup must trigger deeper traces when allow_deeper is true"
    );
}
