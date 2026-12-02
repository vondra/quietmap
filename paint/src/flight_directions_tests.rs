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
        .facade_receivers_grouped(
            &footprint,
            crate::buildings::MAP_FACADE_GROUP_MAX,
            crate::buildings::MAP_FACADE_PAIR_UP_TO,
        )
        .unwrap();
    let points: Vec<Point> = (receivers.iter())
        .filter(|receiver| receiver.position[0].abs() < 11.0)
        .map(|receiver| Point::on_facade(&square, receiver.position, footprint.id, None).unwrap())
        .collect();
    assert_eq!(points.len(), 4);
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
        let by_direction = facade_flights.at_with_scratch(point, pixel, &blended, &mut None);
        let by_direction = by_direction.unwrap().energy;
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

fn ref_heard_through(sums: &[(&[[[f64; PERIODS]; 2]], f64)], h: &Horizons) -> [ByLevel; 3] {
    let (mut out, secs) = ([[[0.0; PERIODS]; LEVELS]; 3], BUILDING_SECTORS / BEARINGS);
    for dir in 0..DIRECTIONS {
        let (mut gains, mut obs, mut asked) = ([0.0; ASKED], 0, false);
        for lvl in 0..LEVELS {
            for &(dense, weight) in sums {
                let [before, after] = dense[dir * LEVELS + lvl];
                if after == [0.0; PERIODS] {
                    continue;
                }
                if !asked && dir < DIRECTIONS - 1 {
                    let (b, e) = (dir / ELEVATIONS, dir % ELEVATIONS);
                    let lo = e.checked_sub(1).map_or(0.0, |i| ELEVATION_LIMITS_DEG[i]);
                    let hi = ELEVATION_LIMITS_DEG.get(e).copied().unwrap_or(90.0);
                    for a in ASKED_ELEVATIONS {
                        let up = ASKED_RANGE_M * (lo + a * (hi - lo)).to_radians().tan();
                        for s in b * secs..(b + 1) * secs {
                            let l = h.loss_toward_sector_db(s, ASKED_RANGE_M, up);
                            if l > 0.0 {
                                gains[obs] = energy(-l);
                                obs += 1;
                            }
                        }
                    }
                }
                asked = true;
                for p in 0..PERIODS {
                    let (mut cn, mut lo) = ((ASKED - obs) as f64, 0.0);
                    for &g in &gains[..obs] {
                        let past = before[p] * g;
                        let take = past < after[p];
                        lo += if take { past } else { 0.0 };
                        cn += if take { 0.0 } else { 1.0 };
                    }
                    let u = after[p] * cn / ASKED as f64;
                    out[0][lvl][p] += weight * (u + lo / ASKED as f64);
                    out[1][lvl][p] += weight * u;
                    out[2][lvl][p] += weight * after[p];
                }
            }
        }
    }
    out
}

type LayerTiles = (Kind, Vec<(TileId, Vec<u8>)>);

fn open_rel(tile: TileId, layers: &[LayerTiles]) -> (tempfile::TempDir, WeatherTable, Files) {
    let wb = encode_weather(&vec![WeatherNode::default(); ROWS * COLUMNS]);
    let root = tempfile::tempdir().unwrap();
    let y = root.path().join("2026");
    std::fs::create_dir(&y).unwrap();
    std::fs::write(y.join("weather"), &wb).unwrap();
    tiles::mark_year_complete(&y, br#"{"year":"2026","as_of":"2027-01-01"}"#, "test").unwrap();
    for (k, items) in layers {
        write_tiles(&y, *k, items).unwrap();
    }
    let files = Files::read(&Release::open(root.path(), "2026").unwrap(), tile).unwrap();
    (root, WeatherTable::parse(&wb).unwrap(), files)
}

fn ref_dense_at(
    sq: &Square,
    pt: &Point,
    weight: &dyn Fn(f64) -> f64,
    within_m: f64,
) -> (Vec<[[f64; PERIODS]; 2]>, bool, bool) {
    use physics::bands::PERIOD_HOURS;
    use physics::doc29::atmosphere::receiver_impedance_db;
    use physics::doc29::boxes::{AircraftBoxAtReceiver, box_pieces_at_receiver};
    use popup::aircraft::boxes::box_passing;
    use tiles::aircraft::Group;

    let mut dense = vec![[[0.0; PERIODS]; 2]; DIRECTIONS * LEVELS];
    let mut tile_bits = vec![[0u32; PERIODS]; DIRECTIONS * LEVELS];
    let mut saw_fractional = false;
    let imp_base = energy(receiver_impedance_db(pt.altitude_m));
    let tile_m = [sq.frame.east_m_per_unit, sq.frame.north_m_per_unit];
    for h in crate::flights::tiles_heard(sq, pt.position, within_m) {
        for index in 0..h.boxes.box_count() {
            let g = h.tile.global(h.boxes.box_centroid(index));
            let xy = sq.frame.metres_of_steps([g.x as f64, g.y as f64]);
            let off = [xy[0] - pt.position[0], xy[1] - pt.position[1]];
            let dist = off[0].hypot(off[1]);
            if dist > AIRCRAFT_REACH_M {
                continue;
            }
            let share = weight(dist);
            if share <= 0.0 {
                continue;
            }
            if share < 1.0 {
                saw_fractional = true;
            }
            let record = h.boxes.aircraft_box(index);
            let imp = match record.place.group {
                Group::FixedWing => imp_base,
                Group::Helicopter => 1.0,
            };
            let box_rx = AircraftBoxAtReceiver {
                centroid_m: [off[0], off[1], record.centroid_altitude_m - pt.altitude_m],
                axis_rad: record.axis_rad,
                gradient: record.gradient,
                gradient_spread: record.gradient_spread,
                piece_length_m: record.piece_length_m,
                levels_db: &record.energy_db,
                tail_levels_db: &record.tail_energy_db,
                lg_scaled_distance: &record.lg_scaled_distance,
                installation_shares: record.installation_shares,
                ground_m: record.place.ground_m - pt.altitude_m,
            };
            let (lo, hi) = box_pieces_at_receiver(&box_rx);
            let part = if hi.is_some() { 0.5 * share } else { share };
            let passing = box_passing(&h.boxes, &record, tile_m).map(|p| part * p);
            let scale = PERIOD_HOURS.map(|hrs| part * imp / (hrs * 3_600.0));
            for piece in std::iter::once(lo).chain(hi) {
                let piece = piece.scaled(scale);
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
                        let slot = dir * LEVELS + level_of(class);
                        dense[slot][0][p] += piece.before_lateral[p];
                        dense[slot][1][p] += after;
                        tile_bits[slot][p] |= 1u32 << (h.number & 31);
                    }
                }
            }
        }
    }
    let two_tiles_in_one_bin = tile_bits
        .iter()
        .any(|ps| ps.iter().any(|&bits| bits.count_ones() >= 2));
    (dense, saw_fractional, two_tiles_in_one_bin)
}

#[test]
fn sparse_heard_through_is_bit_identical_to_dense_reference() {
    use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as enc_obs};
    let tile = TileId { x: 2212, y: 1387 };
    let east = TileId { x: 2213, y: 1387 };
    let frame = tiles::geo::LocalFrame::at(tile.centre());
    let east_frame = tiles::geo::LocalFrame::at(east.centre());
    // Tall neighbour building (id 99) north of the receiver screens the low northern flight line;
    // receiver stands on building 42 so id 99 is not excluded by `own_footprint`.
    let screen = Outline {
        footprint_id: 99,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 40.0,
        vertices: vec![
            [-1200, -450],
            [1200, -450],
            [1200, -350],
            [-1200, -350],
            [-1200, -450],
        ],
    };
    let ls = [
        [[-400.0, 300.0, 120.0], [400.0, 300.0, 120.0]],
        [[-800.0, -2_500.0, 350.0], [800.0, -2_500.0, 350.0]],
        [[2_150.0, -50.0, 180.0], [2_150.0, 450.0, 180.0]],
        [[2_950.0, -50.0, 250.0], [2_950.0, 450.0, 250.0]],
        [[3_020.0, -50.0, 255.0], [3_020.0, 450.0, 255.0]],
    ];
    let east_ls = [
        [[-3_020.0, -50.0, 270.0], [-3_020.0, 450.0, 270.0]],
        [[-2_300.0, -50.0, 325.0], [-2_300.0, 450.0, 325.0]],
    ];
    let east_bytes = low_flight_tile(&east_frame, &east_ls);
    let layers = [
        (Kind::Obstacles, vec![(tile, enc_obs(&[screen]))]),
        (
            Kind::Aircraft,
            vec![
                (tile, low_flight_tile(&frame, &ls)),
                (east, east_bytes.clone()),
            ],
        ),
        (Kind::AircraftFar, vec![(east, east_bytes)]),
    ];
    let (_r, w, f) = open_rel(tile, &layers);
    let (sq, cm) = (
        Square::new(&w, tile, &f).unwrap(),
        frame.east_m_per_unit / 4.0,
    );
    let cs = crate::paint::lattice_points(&sq, 64, 8).unwrap();
    let pts = [0, 1, 9, 10].map(|o| &cs[40 + o]);
    let (near_w, far_w) = (
        |d| FlightWeight::Near.at(d, cm),
        |d| FlightWeight::Far.at(d, cm),
    );
    let near = FlightDirections::at_batch(&sq, &pts, &near_w, 3.0 * cm);
    let far = FlightDirections::at_batch(&sq, &pts, &far_w, AIRCRAFT_REACH_M);
    assert!(near.iter().any(|d| !d.entries.is_empty()));
    assert!(far.iter().any(|d| !d.entries.is_empty()));
    let (mut denses, mut saw_fractional, mut two_tiles_in_one_bin) = (Vec::new(), false, false);
    for (wfn, within) in [
        (&near_w as &dyn Fn(f64) -> f64, 3.0 * cm),
        (&far_w as &dyn Fn(f64) -> f64, AIRCRAFT_REACH_M),
    ] {
        for p in pts {
            let (d, frac, shared) = ref_dense_at(&sq, p, wfn, within);
            denses.push(d);
            saw_fractional |= frac;
            two_tiles_in_one_bin |= shared;
        }
    }
    assert!(saw_fractional, "expected a fractional box weight in (0, 1)");
    assert!(
        two_tiles_in_one_bin,
        "expected two aircraft tiles to add into one (dir, level, period) bin"
    );
    for (sparse, dense) in near.iter().chain(&far).zip(&denses) {
        let mut unpacked = vec![[[0.0; PERIODS]; 2]; DIRECTIONS * LEVELS];
        for d in 0..DIRECTIONS {
            for e in sparse.dir(d) {
                unpacked[d * LEVELS + e.level as usize] = [e.before_lateral, e.after_lateral];
            }
        }
        assert_eq!(
            unpacked
                .iter()
                .map(|ab| ab.map(|p| p.map(f64::to_bits)))
                .collect::<Vec<_>>(),
            dense
                .iter()
                .map(|ab| ab.map(|p| p.map(f64::to_bits)))
                .collect::<Vec<_>>(),
            "sparse FlightDirections differs from scalar reference"
        );
    }
    let ws = [0.35, 0.25, 0.4, 0.0, 0.15, 0.35, 0.3, 0.2];
    let pt = Point::on_facade(&sq, [0.0, 40.0], 42, None).unwrap();
    let h = Horizons::build(&sq.ground, &sq.obstacles, pt.position, pt.altitude_m, 42).unwrap();
    let mut rh = RangeHorizons::default();
    rh.prepare(&h, ASKED_RANGE_M);
    let sp: Vec<_> = near.iter().chain(&far).zip(ws).collect();
    let dn: Vec<_> = denses.iter().map(Vec::as_slice).zip(ws).collect();
    let (g0, g1, g2) = heard_through(&sp, &rh);
    let (e0, _, _) = heard_through(&sp, &RangeHorizons::default());
    let lowered =
        (0..LEVELS).any(|l| (0..PERIODS).any(|p| e0[l][p] > 0.0 && g0[l][p] < 0.99 * e0[l][p]));
    assert!(
        lowered,
        "expected roof 99 to screen a nonzero weighted entry against an empty horizon"
    );
    let b = |x: &ByLevel| x.map(|r| r.map(f64::to_bits));
    assert_eq!(
        [g0, g1, g2].map(|g| b(&g)),
        ref_heard_through(&dn, &h).map(|w| b(&w))
    );
}

#[test]
fn building_levels_skips_unused_scratch_on_quiet_and_rolls_only_squares() {
    use crate::paint::paint_pixels;
    use tiles::aircraft_rolls::{Roll, encode as enc_rolls};
    use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as enc_obs};

    // The horizons, the crossings, the boxed range table's pointer, and the square's address that only
    // a test build keeps (`scratch_bytes`).
    let inline_limit = std::mem::size_of::<Horizons>()
        + std::mem::size_of::<Vec<Crossing>>()
        + 2 * std::mem::size_of::<usize>();
    assert!(
        std::mem::size_of::<FacadeFlightScratch>() <= inline_limit,
        "FacadeFlightScratch reserves prepared arrays inline: {} > {inline_limit}",
        std::mem::size_of::<FacadeFlightScratch>()
    );

    let tile = TileId { x: 2212, y: 1387 };
    let grid = Grid {
        pixels: 64,
        block: 8,
        hum_spacing: 16,
    };
    let bldg = Outline {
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
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();

    // 1. Flight-free square with a road and building: `building_levels` runs and allocates no
    //    flight scratch.
    let road = tiles::sources::encode(
        &[tiles::sources::Piece {
            ends: [[2200, -1500], [2200, 1500]],
            attribute: 0,
        }],
        &[tiles::sources::Attribute {
            layer: Layer::Road,
            height_m: 0.05,
            ground_percent: 0,
            platform_half_width_m: 5.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            group_key: 1,
            emission: [[66.0; physics::bands::BANDS]; PERIODS],
            display: vec![serde_json::json!("lane")],
        }],
        &[],
    );
    let (_r1, w1, f1) = open_rel(
        tile,
        &[
            (
                Kind::Obstacles,
                vec![(tile, enc_obs(std::slice::from_ref(&bldg)))],
            ),
            (Kind::Sources, vec![(tile, road)]),
        ],
    );
    let sq1 = Square::new(&w1, tile, &f1).unwrap();
    let (sc1, rg1, road_cell) = pool.install(|| {
        scratch_bytes::take(&sq1);
        let corners = corners_of(&sq1, grid, None).unwrap().unwrap();
        let painted = paint_pixels(&sq1, grid, None, corners).unwrap();
        let cell = painted.lden[32 * grid.pixels + 32][Layer::Road as usize];
        let [scratches, ranges] = scratch_bytes::take(&sq1);
        (scratches, ranges, cell)
    });
    assert!(road_cell < crate::levels::SILENCE, "building was painted");
    assert_eq!((sc1, rg1), (0, 0), "quiet square allocated flight scratch");

    // 2. Rolls-only square above 25 dB: allocates horizon scratch only, zero RangeHorizons bytes.
    let roll = Roll {
        start: [0, 800],
        heading_rad: 0.0,
        length_m: 1_800.0,
        speed_ms: 77.2,
        field_m: 0.0,
        class: 0,
        landing: false,
        movements_per_day: [80.0, 0.0, 0.0],
    };
    let (_r2, w2, f2) = open_rel(
        tile,
        &[
            (Kind::Obstacles, vec![(tile, enc_obs(&[bldg]))]),
            (Kind::AircraftRolls, vec![(tile, enc_rolls(&[roll]))]),
        ],
    );
    let sq2 = Square::new(&w2, tile, &f2).unwrap();
    assert!(!sq2.has_aircraft_boxes() && !sq2.rolls.is_empty());
    let (sc2, rg2, bldg_cell) = pool.install(|| {
        scratch_bytes::take(&sq2);
        let corners = corners_of(&sq2, grid, None).unwrap().unwrap();
        let painted = paint_pixels(&sq2, grid, None, corners).unwrap();
        let cell = painted.lden[32 * grid.pixels + 32][Layer::Aircraft as usize];
        let [scratches, ranges] = scratch_bytes::take(&sq2);
        (scratches, ranges, cell)
    });
    assert!(
        bldg_cell < crate::levels::SILENCE,
        "rolls must exceed threshold"
    );
    // Each of the preparation pool's jobs makes its own scratch: their number is the pool's, their size
    // the check above holds.
    assert!(sc2 > 0, "rolls-only square should use horizon scratch");
    assert_eq!(rg2, 0, "rolls-only square must not allocate RangeHorizons");
}
