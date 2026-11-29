//! A façade receiver's flights: a building between two flight lines, a receiver's flights against
//! every box summed at it, and what an obstacle does to the passes.

use super::*;
use crate::buildings::field_pixel;
use crate::paint::{corners_of, metres_at};
use crate::square::Files;
use physics::weather::{COLUMNS, ROWS, WeatherNode, WeatherTable, encode as encode_weather};
use popup::release::Release;
use tiles::Kind;
use tiles::geo::TileId;
use tiles::sources::Layer;
use tiles::square::write_tiles;

/// One aircraft tile holding a box for each of `lines`, a level A320 pass from one end to the other
/// (frame metres east, north and up), five a day.
fn low_flight_tile(frame: &tiles::geo::LocalFrame, lines: &[[[f64; 3]; 2]]) -> Vec<u8> {
    use physics::doc29::box_sums::{BoxSums, SegmentEnergies};
    use physics::doc29::profiles_generated::profile_idx;
    use physics::doc29::segment::{AircraftType, SegmentEmission};
    use physics::doc29::thrust::SegmentFlight;
    use tiles::aircraft::{AircraftBox, BoxPlace, Flight, FlightPiece, Group, encode};

    let to_step = |xy: [f64; 2]| {
        [
            (xy[0] * 32_768.0 / frame.east_m_per_unit).round() as i16,
            (-xy[1] * 32_768.0 / frame.north_m_per_unit).round() as i16,
        ]
    };
    let (mut boxes, mut flown, mut pieces) = (Vec::new(), Vec::new(), Vec::new());
    for (line, &[start, end]) in lines.iter().enumerate() {
        let flight = SegmentFlight {
            departure: true,
            on_ground: false,
            speed_kt: 140.0,
            pressure_altitude_m: start[2],
            climb_sine: 0.0,
            acceleration_ms2: None,
            height_above_field_m: start[2],
        };
        let aircraft = AircraftType::of(profile_idx("A320"), "A320");
        let emission = SegmentEmission::new(&aircraft, &flight, false).unwrap();
        let mut sums = BoxSums::default();
        sums.add(
            &SegmentEnergies::of(&emission.npd_distance_levels()),
            emission.installation,
            [1.0, 0.0, 0.0],
            start,
            end,
        );
        let values = sums.values().unwrap();
        let centroid = to_step([values.centroid_m[0], values.centroid_m[1]]);
        boxes.push(AircraftBox {
            place: BoxPlace {
                zoom: 18,
                cell: centroid.map(|c| ((i32::from(c) + 16_384) / 512) as u16),
                group: Group::FixedWing,
                ground_m: 0.0,
                clearance_m: start[2],
                height_m: 10.0,
                centroid,
                first_piece: line as u32,
                piece_count: 1,
                loudest_lamax_db: 95.0,
            },
            centroid_altitude_m: values.centroid_m[2],
            axis_rad: values.axis_rad,
            gradient: values.gradient,
            gradient_spread: values.gradient_spread,
            piece_length_m: values.piece_length_m,
            flights_per_day: [5.0, 0.0, 0.0],
            energy_db: values.levels_db,
            tail_energy_db: values.tail_levels_db,
            lg_scaled_distance: values.scaled_distance_m.map(f64::log10),
            installation_shares: values.installation_shares,
        });
        flown.push(Flight {
            icao: 0x0011_2233 + line as u32,
            callsign: *b"TEST123 ",
            type_designator: *b"A320",
            start_unix: 1_700_000_000,
        });
        pieces.push(FlightPiece {
            flight: line as u32,
            ends: [to_step([start[0], start[1]]), to_step([end[0], end[1]])],
            altitudes_m: [start[2], end[2]],
            speed_kt: 140.0,
            class: profile_idx("A320") as u16,
            power_code: emission.power.code(),
            flags: 1,
            period: 0,
        });
    }
    encode(&boxes, &flown, &pieces)
}

/// A building hears the flights its façades hear: between two low flight lines, north and south
/// of it, each of its walls hears one and stands behind the building from the other, so its
/// aircraft level lies well under the open ground's beside it, which hears both. The block
/// corners' blend, which no wall of its own screens, painted it as loud as that ground.
#[test]
fn a_building_hears_the_flights_its_facades_hear() {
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
    // About 460 m east-west and 135 m north-south at 50 deg N.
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
    let frame = tiles::geo::LocalFrame::at(tile.centre());
    let lines = [1500.0, -1500.0].map(|north| [[-1000.0, north, 300.0], [1000.0, north, 300.0]]);
    let flights = low_flight_tile(&frame, &lines);
    write_tiles(&year, Kind::Aircraft, &[(tile, flights)]).unwrap();
    let release = Release::open(root.path(), "2026").unwrap();
    let files = Files::read(&release, tile).unwrap();
    let square = Square::new(&weather, tile, &files).unwrap();
    let corners = corners_of(&square, grid, None).unwrap().unwrap();
    let painted = paint_pixels(&square, grid, None, corners).unwrap();
    let aircraft_at = |x: usize, y: usize| {
        let inside = (square.obstacles)
            .enclosing_building_id(metres_at(
                &square,
                grid.pixels,
                x as f64 + 0.5,
                y as f64 + 0.5,
            ))
            .unwrap();
        let cell = painted.lden[y * grid.pixels + x][Layer::Aircraft as usize];
        assert!(
            cell < crate::levels::SILENCE,
            "pixel {x},{y} hears no flight"
        );
        (inside, i32::from(cell))
    };
    let (building, north, south) = (
        aircraft_at(32, 32),
        aircraft_at(32, 30),
        aircraft_at(32, 34),
    );
    assert_eq!((building.0, north.0, south.0), (Some(42), None, None));
    // Cells are half decibels: the building at least 2 dB under the quieter open ground.
    assert!(
        building.1 + 4 <= north.1.min(south.1),
        "the building {} against the ground north {} and south {} of it (half dB)",
        building.1,
        north.1,
        south.1
    );
    // The receivers in the middle of the long walls, at a finer grid's lattice: each hears within
    // 1 dB of every box summed through its horizons (one line; both lines are 3 dB more).
    let fine = Grid {
        pixels: 256,
        block: 8,
        hum_spacing: 16,
    };
    let footprint = (square.obstacles.enclosing_building([0.0, 0.0]).unwrap()).unwrap();
    let receivers = (square.obstacles)
        .facade_receivers_by_twos(&footprint)
        .unwrap();
    let points: Vec<Point> = (receivers.iter())
        .filter(|receiver| receiver.position[0].abs() < 6.0)
        .map(|receiver| Point::on_facade(&square, receiver.position, footprint.id, None).unwrap())
        .collect();
    assert_eq!(points.len(), 2);
    let pixels: Vec<usize> = (points.iter())
        .map(|point| field_pixel(&square, fine.pixels, point.position))
        .collect();
    let corner_points = crate::paint::lattice_points(&square, fine.pixels, fine.block).unwrap();
    let corner_flights =
        crate::flights::flights_at_corners(&square, fine, &corner_points, None).unwrap();
    let facade_flights =
        crate::flight_directions::FacadeFlights::new(&square, fine, &corner_points, &pixels)
            .unwrap();
    for (point, &pixel) in points.iter().zip(&pixels) {
        let level = |energy: &[f64; 3]| 10.0 * physics::bands::lden_energy(energy).log10();
        // The corners' blend at the pixel, as `PointPainter::place_of` places it.
        let (n, block) = (fine.pixels, fine.block);
        let (x, y) = (pixel % n, pixel / n);
        let first = (y / block) * (n / block + 1) + x / block;
        let around = [
            first,
            first + 1,
            first + n / block + 1,
            first + n / block + 2,
        ]
        .map(|corner| &corner_flights[corner]);
        let within = |t: usize| ((t % block) as f64 + 0.5) / block as f64;
        let blended = crate::flights::blend_flights(around, within(x), within(y));
        let by_direction = (facade_flights.at(point, pixel, &blended).unwrap()).energy;
        let summed = crate::flights::aircraft_sums(&square, point)
            .unwrap()
            .energy;
        assert!(
            (level(&by_direction) - level(&summed)).abs() <= 1.0,
            "by direction {:.2} dB, every box {:.2} dB",
            level(&by_direction),
            level(&summed)
        );
    }
}

/// A wall lowers the passes behind it and keeps them as long, what comes past it stays as it is,
/// and a stream is taken by its level wherever it is kept among the classes (merged streams stand
/// at their first class).
#[test]
fn passes_behind_an_obstacle_are_lowered_and_stay_as_long() {
    let mut flights = FlightSums::default();
    // Passes at 60 dB a tenth of the day.
    (
        flights.energy[0],
        flights.passes.energy[0][0],
        flights.passes.passing[0][0],
    ) = (1e5, 1e5, 0.1);
    let at_60_db = FlightPasses::pass_class(1e5, 0.1).unwrap();
    let heard = flights.heard_as(&|_, class| {
        assert_eq!(class, at_60_db);
        (0.4, 0.25)
    });
    assert!((heard.energy[0] - 0.4e5).abs() < 1e-6);
    let passing: f64 = heard.passes.passing[0].iter().sum();
    assert!(
        (passing - 0.1).abs() < 1e-12,
        "as long as before: {passing}"
    );
    assert!((heard.passes.passing[0][at_60_db] - 0.025).abs() < 1e-12);
    // The other three quarters of the time carry 0.15 of the energy: 7 dB lower.
    let lowered = FlightPasses::pass_class(0.15e5, 0.075).unwrap();
    assert!(lowered < at_60_db);
    assert!((heard.passes.passing[0][lowered] - 0.075).abs() < 1e-12);
    assert!((heard.passes.energy[0][lowered] - 0.15e5).abs() < 1e-6);
}
