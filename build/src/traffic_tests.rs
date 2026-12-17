//! Tests for `traffic`.

use super::*;

fn row(a: (i32, i32), b: (i32, i32), class: u8) -> RoadRow {
    RoadRow {
        ends: [a, b],
        class,
        length_m: 100.0,
        open: true,
        tunnel: false,
        country: u16::from_le_bytes(*b"CZ"),
        direction: 0,
        access: 0,
    }
}

fn loads(per_row: Vec<f64>) -> Loads {
    Loads {
        per_row,
        country: HashMap::new(),
        fallback_country: 0,
    }
}

#[test]
fn a_cul_de_sac_carries_its_houses_and_its_access_street_all_behind_it() {
    // Main road 0-1; a street 1-2-3 off it with a branch 2-4.
    let roads = vec![
        row((0, 0), (1, 0), 3),
        row((1, 0), (2, 0), 5),
        row((2, 0), (3, 0), 5),
        row((2, 0), (2, 1), 5),
    ];
    let (flows, shortcut) = trees(&roads, &loads(vec![500.0, 10.0, 20.0, 30.0]));
    assert!(flows[0].is_nan());
    assert_eq!(&flows[1..], &[60.0, 20.0, 30.0]);
    assert_eq!(
        shortcut, [false; 4],
        "a cul-de-sac and its branch are no shortcut"
    );
}

#[test]
fn a_street_between_two_points_equally_far_from_the_main_road_drains_once() {
    // Main road 0-1; streets 1-2 and 1-3, and 2-3 joining their ends, both 100 m from 1: the
    // joining street's trips reach the main road, through one of the two, not lost.
    let roads = vec![
        row((0, 0), (1, 0), 3),
        row((1, 0), (2, 0), 5),
        row((1, 0), (1, 1), 5),
        row((2, 0), (1, 1), 5),
    ];
    let (flows, _) = trees(&roads, &loads(vec![500.0, 10.0, 20.0, 30.0]));
    assert_eq!(flows[1] + flows[2], 60.0);
}

#[test]
fn a_street_between_two_main_roads_drains_each_trip_once() {
    // Two main roads, a street 1-2-3 joining them, a cul-de-sac 2-5.
    let roads = vec![
        row((0, 0), (1, 0), 2),
        row((3, 0), (4, 0), 2),
        row((1, 0), (2, 0), 5),
        row((2, 0), (3, 0), 5),
        row((2, 0), (2, 5), 5),
    ];
    let (flows, shortcut) = trees(&roads, &loads(vec![0.0, 0.0, 4.0, 4.0, 10.0]));
    assert_eq!(
        shortcut,
        [false, false, true, true, false],
        "the street joins two main roads that do not meet"
    );
    // Node 2 lies 100 m from both ends: its trips drain to one of them, never both.
    assert_eq!(flows[4], 10.0);
    assert!((flows[2] + flows[3] - 18.0).abs() < 1e-9);
}

#[test]
fn homes_and_shops_make_dev4s_trips() {
    let tables = &crate::source_tables::SourceTables::test_fixture().trips;
    assert_eq!(building_load(tables, 11, 2, Some(150.0)), (2.0, 0.0));
    assert_eq!(building_load(tables, 0, 4, Some(400.0)), (20.0, 0.0));
    assert_eq!(
        building_load(tables, 0, 3, Some(200.0)),
        (2.0, 0.0),
        "a villa"
    );
    assert_eq!(
        building_load(tables, 0, 1, Some(120.0)),
        (1.0, 0.0),
        "a house"
    );
    assert_eq!(
        building_load(tables, 0, 1, Some(18.0)),
        (0.0, 0.0),
        "a garage"
    );
    assert_eq!(building_load(tables, 1, 2, Some(500.0)), (0.0, 120.0));
    // A hotel of 3,000 m2 has 35 rooms of 85.4 m2: 2.45 trips each; one of 90,000 m2 its 1,054.
    let (_, hotel) = building_load(tables, 6, 3, Some(1_000.0));
    assert!((hotel - 3_000.0 / 85.4 * 2.45).abs() < 0.1, "{hotel}");
    let (_, resort) = building_load(tables, 6, 9, Some(10_000.0));
    assert!((resort - 90_000.0 / 85.4 * 2.45).abs() < 3.0, "{resort}");
    assert_eq!(building_load(tables, 10, 1, Some(20.0)), (0.0, 0.0));
    assert_eq!(
        building_load(tables, 14, 1, Some(18.0)),
        (1.0, 0.0),
        "an unknown code is plain dwellings, never a shed"
    );
    assert_eq!(trips_per_dwelling(tables, u16::from_le_bytes(*b"AT")), 3.4);
}

/// The neighbourhood's box sums match adding the cells one by one, across the square edges
/// and the antimeridian, and stop at the neighbourhood's edge.
#[test]
fn surroundings_sum_boxes_like_cell_by_cell() {
    let square = Square { x: 0, y: 200 };
    let mut grids = HashMap::new();
    for neighbour in square.with_neighbours() {
        let grid: Vec<f32> = (0..GRID_SIDE * GRID_SIDE)
            .map(|k| ((k * 7 + neighbour.x as usize * 13 + neighbour.y as usize) % 11) as f32)
            .collect();
        grids.insert(neighbour, grid);
    }
    let around = Surroundings::from_grids(square, &grids);
    let brute = |at: (i32, i32), radius_m: f64| {
        let reach = (radius_m / metres_per_z30(at.1) / CELL_Z30 as f64).round() as i64;
        let column = i64::from(at.0) / CELL_Z30;
        let row = (i64::from(SQUARES_PER_AXIS) * SQUARE_Z30 - 1 - i64::from(at.1)) / CELL_Z30;
        let side = GRID_SIDE as i64;
        let world_columns = i64::from(SQUARES_PER_AXIS) * side;
        let mut sum = 0.0;
        for r in row - reach..=row + reach {
            for c in column - reach..=column + reach {
                let c = c.rem_euclid(world_columns);
                let cell_square = Square {
                    x: (c / side) as u32,
                    y: (r / side) as u32,
                };
                if let Some(grid) = grids.get(&cell_square) {
                    sum += f64::from(grid[(r % side * side + c % side) as usize]);
                }
            }
        }
        sum
    };
    let north = (i64::from(SQUARES_PER_AXIS) - 200) * SQUARE_Z30;
    for (dx, dy, radius) in [
        (3, 5, 1_000.0),
        (250, 3, 5_000.0),
        (2, 250, 15_000.0),
        (128, 128, 50_000.0),
    ] {
        let at = (
            (dx * CELL_Z30) as i32 + 1,
            (north - dy * CELL_Z30 - 1) as i32,
        );
        let (fast, slow) = (around.around(at, radius), brute(at, radius));
        assert!(
            (fast - slow).abs() < 1e-6,
            "{dx} {dy} {radius}: {fast} vs {slow}"
        );
    }
}

/// A villa's residents' cars park on its plot (15 % on the street, none in a lot), a block of
/// flats' cars and a shop's visitors mostly on the street (55 %), the rest in a lot; a
/// dwelling's trips at its country's rate, Czechia's 3.4 a day as China's 1.38.
#[test]
fn houses_park_on_their_plots_and_flats_on_the_street() {
    let tables = &crate::source_tables::SourceTables::test_fixture().trips;
    let load = |(dwellings, trips)| BuildingLoad {
        at: (0, 0),
        dwellings,
        trips,
    };
    let close = |got: [f64; 3], want: [f64; 3]| {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
            "{got:?} {want:?}"
        )
    };
    let villa = load(building_load(tables, 0, 3, Some(200.0)));
    assert_eq!((villa.dwellings, villa.trips), (2.0, 0.0));
    close(parking_trip_ends(&villa, 3.4), [6.8, 6.8 * 0.15, 0.0]);
    let flats = load(building_load(tables, 0, 5, Some(600.0)));
    assert_eq!(flats.dwellings, 37.0);
    close(
        parking_trip_ends(&flats, 1.38),
        [37.0 * 1.38, 37.0 * 1.38 * 0.55, 37.0 * 1.38 * 0.45],
    );
    let shop = load(building_load(tables, 1, 2, Some(500.0)));
    assert_eq!((shop.dwellings, shop.trips), (0.0, 120.0));
    close(parking_trip_ends(&shop, 1.38), [120.0, 66.0, 54.0]);
}

#[test]
fn traffic_files_round_trip() {
    let traffic = SquareTraffic {
        flows: vec![1.5, f32::NAN, 7.0],
        shortcut: vec![true, false, false],
        grid: (0..GRID_SIDE * GRID_SIDE).map(|i| i as f32).collect(),
    };
    let back = SquareTraffic::decode(&traffic.encode()).unwrap();
    assert_eq!(back.flows[0], 1.5);
    assert!(back.flows[1].is_nan());
    assert_eq!(back.shortcut, traffic.shortcut);
    assert_eq!(back.grid, traffic.grid);
    // The grid alone, as the sources read it from the file.
    let out = std::env::temp_dir().join(format!("qm-traffic-grid-{}", std::process::id()));
    let square = Square { x: 1, y: 2 };
    let file = path(&out, square);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, traffic.encode()).unwrap();
    assert_eq!(read_grid(&out, square).unwrap().unwrap(), traffic.grid);
    // A file of the format before, a cut one and one with bytes after its grid are no traffic
    // files to resume from or read: a resumed build writes them again.
    assert!(written_in_this_format(&file));
    let mut earlier = traffic.encode();
    earlier[..8].copy_from_slice(b"QMTRAF02");
    let mut longer = traffic.encode();
    longer.push(0);
    for bytes in [earlier, traffic.encode()[..8].to_vec(), longer] {
        std::fs::write(&file, bytes).unwrap();
        assert!(!written_in_this_format(&file));
        assert!(read(&out, square).is_err() && read_grid(&out, square).is_err());
    }
    std::fs::remove_dir_all(&out).unwrap();
}

/// A building over a tunnel joins the street beside it, not the road under the ground.
#[test]
fn a_building_over_a_tunnel_joins_its_street() {
    let tables = &crate::source_tables::SourceTables::test_fixture().trips;
    let tunnel = RoadRow {
        tunnel: true,
        ..row((0, 0), (1_000, 0), 2)
    };
    let roads = vec![tunnel, row((0, 300), (1_000, 300), 5)];
    let buildings = [BuildingLoad {
        at: (500, 50),
        dwellings: 2.0,
        trips: 0.0,
    }];
    let metres = |(x, y): (i32, i32)| [f64::from(x) * 0.1, f64::from(y) * 0.1];
    let loads = assign(tables, &roads, &buildings, 0.1, &metres);
    assert_eq!(loads.per_row[0], 0.0);
    assert!(loads.per_row[1] > 0.0);
}
