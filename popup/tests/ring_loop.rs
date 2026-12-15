//! The ring loop on a synthetic release (flat ocean, one tile of road pieces): the fast answer
//! stays within 0.1 dB of the exact one while evaluating fewer pieces, the list's last row counts
//! the sources it holds, a click inside a building answers at the façade facing the road, a road on
//! a bridge emits from its deck, a click answers the same bytes every time, and a complete release
//! is required.

use physics::bands::{BANDS, PERIODS};
use physics::weather::{COLUMNS, ROWS, SECTORS, WeatherNode, encode as encode_weather};
use popup::answer::{Options, answer};
use popup::json::update_line;
use popup::release::Release;
use std::path::{Path, PathBuf};
use tiles::Kind;
use tiles::geo::{LocalFrame, TileId};
use tiles::obstacles::{EnvelopeClass, Outline, OutlineKind, encode as encode_obstacles};
use tiles::sources::{Attribute, Deck, Layer, Piece, encode};
use tiles::square::write_tiles;

const TILE: TileId = TileId { x: 2212, y: 1387 };

fn release_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("qm-ring-loop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("2026")).unwrap();
    let weather = vec![
        WeatherNode {
            percent: [[50u8; SECTORS]; PERIODS],
            ..WeatherNode::default()
        };
        ROWS * COLUMNS
    ];
    std::fs::write(root.join("2026").join("weather"), encode_weather(&weather)).unwrap();
    root
}

/// Road pieces of 100 m running north-south at `distances` east of the tile centre: one road, or
/// with `separate` each piece a road of its own.
fn write_roads(root: &Path, distances: &[f64], separate: bool) {
    write_roads_on(root, distances, separate, None);
}

/// [`write_roads`], every piece on a bridge's deck at `deck_m` when given.
fn write_roads_on(root: &Path, distances: &[f64], separate: bool, deck_m: Option<[f64; 2]>) {
    let steps_per_metre = steps_per_metre();
    let half = (50.0 * steps_per_metre).round() as i16;
    let pieces: Vec<Piece> = distances
        .iter()
        .enumerate()
        .map(|(index, &distance)| {
            let x = (distance * steps_per_metre).round() as i16;
            Piece {
                ends: [[x, -half], [x, half]],
                attribute: if separate { index as u32 } else { 0 },
            }
        })
        .collect();
    let roads = if separate { distances.len() } else { 1 };
    let attributes: Vec<Attribute> = (0..roads)
        .map(|index| Attribute {
            layer: Layer::Road,
            height_m: 0.05,
            ground_percent: 0,
            platform_half_width_m: 5.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            group_key: index as u64 + 1,
            emission: [[70.0; BANDS]; PERIODS],
            display: vec![serde_json::Value::from(format!("test road {index}"))],
        })
        .collect();
    let decks: Vec<Deck> = deck_m
        .map(|altitude_m| {
            (0..pieces.len() as u32)
                .map(|piece| Deck { piece, altitude_m })
                .collect()
        })
        .unwrap_or_default();
    write_tiles(
        &root.join("2026"),
        Kind::Sources,
        &[(TILE, encode(&pieces, &attributes, &decks))],
    )
    .unwrap();
}

/// Int16 steps per metre east in the tile's frame.
fn steps_per_metre() -> f64 {
    32_768.0 / LocalFrame::at(TILE.centre()).east_m_per_unit
}

/// A 20 m square building, 15 m tall, centred on the tile centre.
fn write_building(root: &Path) {
    let s = (10.0 * steps_per_metre()).round() as i16;
    let outline = Outline {
        footprint_id: 7,
        kind: OutlineKind::Exterior,
        envelope: EnvelopeClass::Residential,
        height_m: 15.0,
        vertices: vec![[-s, s], [s, s], [s, -s], [-s, -s], [-s, s]],
    };
    write_tiles(
        &root.join("2026"),
        Kind::Obstacles,
        &[(TILE, encode_obstacles(&[outline]))],
    )
    .unwrap();
}

/// The last update of a click `east_m` east of the tile centre: road Lden energy and the
/// building's exposed receiver count, if the click is inside a building.
fn click(release: &Release, east_m: f64) -> (f64, Option<usize>) {
    let frame = LocalFrame::at(TILE.centre());
    let (lat, lon) = frame.to_mercator([east_m, 0.0]).to_degrees();
    let mut last = None;
    answer(
        release,
        lat,
        lon,
        &Options {
            exact: true,
            source: Vec::new(),
            piece: None,
            surroundings: None,
            address: false,
        },
        &mut |update| {
            let road = update
                .layers
                .iter()
                .find(|layer| layer.layer == Layer::Road)
                .unwrap();
            let receivers = update.building.map(|(building, _)| building.receivers);
            last = Some((physics::bands::lden_energy(&road.energy), receivers));
            Ok(())
        },
    )
    .unwrap();
    last.unwrap()
}

/// The road layer's per-period energies and evaluated count of the last update.
fn road_answer(release: &Release, exact: bool) -> ([f64; PERIODS], usize, usize) {
    let (lat, lon) = TILE.centre().to_degrees();
    let mut last = None;
    answer(
        release,
        lat,
        lon,
        &Options {
            exact,
            source: Vec::new(),
            piece: None,
            surroundings: None,
            address: false,
        },
        &mut |update| {
            let road = update
                .layers
                .iter()
                .find(|layer| layer.layer == Layer::Road)
                .unwrap();
            last = Some((road.energy, road.evaluated, update.rows.len()));
            Ok(())
        },
    )
    .unwrap();
    last.unwrap()
}

#[test]
fn the_fast_answer_is_within_a_tenth_of_a_decibel_of_the_exact_one() {
    let root = release_root("fast");
    let distances: Vec<f64> = (0..40)
        .map(|i| 20.0 * 1.15f64.powi(i))
        .filter(|d| *d < 2_900.0)
        .collect();
    write_roads(&root, &distances, false);
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let (exact, exact_count, contributors) = road_answer(&release, true);
    let (fast, fast_count, _) = road_answer(&release, false);
    assert_eq!(exact_count, distances.len());
    assert_eq!(contributors, 1, "every piece shares one display group");
    for period in 0..PERIODS {
        let difference = 10.0 * (exact[period] / fast[period]).log10();
        assert!(
            (0.0..=0.1).contains(&difference),
            "period {period}: {difference} dB"
        );
    }
    assert!(fast_count < exact_count, "{fast_count} of {exact_count}");
    std::fs::remove_dir_all(&root).unwrap();
}

/// The list's last row counts the sources it holds: of forty roads the thirty listed leave ten.
#[test]
fn the_last_row_counts_the_sources_the_list_leaves_out() {
    let root = release_root("rest");
    let distances: Vec<f64> = (0..40).map(|i| 30.0 + 20.0 * f64::from(i)).collect();
    write_roads(&root, &distances, true);
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let (lat, lon) = TILE.centre().to_degrees();
    let mut last = None;
    answer(
        &release,
        lat,
        lon,
        &Options {
            exact: true,
            source: Vec::new(),
            piece: None,
            surroundings: None,
            address: false,
        },
        &mut |update| {
            let road = update
                .layers
                .iter()
                .find(|layer| layer.layer == Layer::Road)
                .unwrap();
            last = Some((update.rows.len(), road.unlisted_sources));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(last.unwrap(), (30, 10));
    std::fs::remove_dir_all(&root).unwrap();
}

/// A click answers the same bytes every time: nothing it sums or ranks follows the order of a
/// hashed map, which changes from run to run (Prague's Vinohrady read its rest share an ulp apart).
/// 300 road pieces of 20 streets, each street a row of many parts.
#[test]
fn a_click_answers_the_same_bytes_every_time() {
    let root = release_root("same-bytes");
    let steps_per_metre = steps_per_metre();
    let half = (50.0 * steps_per_metre).round() as i16;
    let pieces: Vec<Piece> = (0..300)
        .map(|i| {
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let x = (side * (15.0 + 7.3 * f64::from(i)) * steps_per_metre).round() as i16;
            Piece {
                ends: [[x, -half], [x, half]],
                attribute: i,
            }
        })
        .collect();
    let attributes: Vec<Attribute> = (0..300u32)
        .map(|piece| Attribute {
            layer: Layer::Road,
            height_m: 0.05,
            ground_percent: 0,
            platform_half_width_m: 5.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            group_key: u64::from(piece) + 1,
            emission: [[60.0 + f64::from(piece % 7); BANDS]; PERIODS],
            display: vec![serde_json::Value::from(format!("street {}", piece % 20))],
        })
        .collect();
    write_tiles(
        &root.join("2026"),
        Kind::Sources,
        &[(TILE, encode(&pieces, &attributes, &[]))],
    )
    .unwrap();
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let (lat, lon) = TILE.centre().to_degrees();
    let final_answer = || {
        let mut last = None;
        answer(&release, lat, lon, &Options::default(), &mut |update| {
            let mut line: serde_json::Value =
                serde_json::from_str(&update_line(update, 1)?).unwrap();
            line.as_object_mut().unwrap().remove("stats");
            last = Some(line.to_string());
            Ok(())
        })
        .unwrap();
        last.unwrap()
    };
    let first = final_answer();
    for _ in 0..4 {
        assert_eq!(final_answer(), first);
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// A road on a bridge emits from its deck: each traced ray of the piece (100 m from north to south,
/// 30 m east of the click) starts on the deck rising from 30 m at its north end to 50 m at its
/// south end, plus the road's 0.05 m; on the ground it starts at the sea level under it.
#[test]
fn a_road_on_a_bridge_emits_from_its_deck() {
    for (name, deck_m) in [("ground", None), ("deck", Some([30.0, 50.0]))] {
        let root = release_root(name);
        write_roads_on(&root, &[30.0], false, deck_m);
        tiles::mark_year_complete(
            &root.join("2026"),
            br#"{"year":"2026","as_of":"2026-10-31"}"#,
            "test",
        )
        .unwrap();
        let release = Release::open(&root, "2026").unwrap();
        let (lat, lon) = TILE.centre().to_degrees();
        let mut pieces = Vec::new();
        answer(
            &release,
            lat,
            lon,
            &Options {
                exact: false,
                source: vec![1],
                piece: Some(0),
                surroundings: None,
                address: false,
            },
            &mut |update| {
                pieces = update.pieces.clone();
                Ok(())
            },
        )
        .unwrap();
        let rays = &pieces[0].rays;
        assert!(rays.len() > 1 && rays.iter().all(|ray| ray.profile.is_some()));
        for ray in rays {
            // The piece starts at its north end (+50 m) and ends at its south end (-50 m).
            let fraction = (50.0 - ray.from_m[1]) / 100.0;
            let expected = deck_m.map_or(0.0, |[north, south]| north + fraction * (south - north));
            let altitude = ray.profile.as_ref().unwrap().source_altitude_m;
            assert!(
                (altitude - (expected + 0.05)).abs() < 0.01,
                "{name}: {altitude} at {:?}",
                ray.from_m
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// An asked source's sound path lists every piece of it, each evaluated, loudest first, adding up
/// to the source (one group here, the whole layer), the loudest traced ray by ray.
#[test]
fn an_asked_source_lists_every_piece_of_it() {
    let root = release_root("listed");
    write_roads(&root, &[30.0, 60.0, 90.0, 120.0], false);
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let (lat, lon) = TILE.centre().to_degrees();
    let mut last = None;
    answer(
        &release,
        lat,
        lon,
        &Options {
            exact: false,
            source: vec![1],
            piece: None,
            surroundings: None,
            address: false,
        },
        &mut |update| {
            let road = update
                .layers
                .iter()
                .find(|layer| layer.layer == Layer::Road);
            last = Some((road.unwrap().energy, update.pieces.clone()));
            Ok(())
        },
    )
    .unwrap();
    let (road, pieces) = last.unwrap();
    assert_eq!(pieces.len(), 4);
    for period in 0..PERIODS {
        let summed: f64 = pieces.iter().map(|piece| piece.energy[period]).sum();
        assert!(
            (summed / road[period] - 1.0).abs() < 1e-9,
            "{summed} {road:?}"
        );
    }
    assert!(
        pieces
            .windows(2)
            .all(|pair| pair[0].energy[0] >= pair[1].energy[0])
    );
    assert!(
        pieces
            .iter()
            .all(|piece| piece.trace.is_some() && !piece.rays.is_empty())
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_click_inside_a_building_answers_as_the_exterior_anchored_facade_mean() {
    let root = release_root("building");
    write_roads(&root, &[40.0], false);
    write_building(&root);
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let (inside_west, receivers_west) = click(&release, -6.0);
    let (inside_east, receivers_east) = click(&release, 6.0);
    let count = receivers_west.expect("the click stands in the building");
    assert_eq!(receivers_east, Some(count));
    assert!(count >= 16, "expected all exposed receivers, got {count}");
    assert_eq!(
        inside_west, inside_east,
        "opposite clicks in one building must give bit-identical energy"
    );
    // Outdoors behind the building is screened; the building mean lies strictly between back and front.
    let (behind, none_behind) = click(&release, -15.0);
    let (front, none_front) = click(&release, 11.0);
    assert!(none_behind.is_none() && none_front.is_none());
    assert!(
        inside_west > behind && inside_west < front,
        "mean {inside_west} should sit between back {behind} and front {front}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Point sources on the north edge of the northernmost read tile: their rays start on the edge
/// and must stay in their own tile, the tile beyond not being read yet (a click in the Brdy
/// failed so before lattice points returned to the lattice exactly).
#[test]
fn a_source_on_the_edge_of_the_read_block_is_answered() {
    let root = release_root("edge");
    let (lat, lon) = (49.758, 13.865);
    let centre = TileId::containing(tiles::geo::Mercator::from_degrees(lat, lon));
    let north = TileId {
        x: centre.x + 1,
        y: centre.y - 1,
    };
    let attributes = [Attribute {
        layer: Layer::Building,
        height_m: 5.0,
        ground_percent: 0,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 3.5,
        footprint_id: 0,
        group_key: 2,
        emission: [[80.0; BANDS]; PERIODS],
        display: vec![serde_json::Value::from("edge")],
    }];
    // Many points along the edge: whether one rounds across it depends on its position.
    let pieces: Vec<Piece> = (-16_384..16_384)
        .step_by(16)
        .map(|x| Piece {
            ends: [[x, -16_384], [x, -16_384]],
            attribute: 0,
        })
        .collect();
    write_tiles(
        &root.join("2026"),
        Kind::Sources,
        &[(north, encode(&pieces, &attributes, &[]))],
    )
    .unwrap();
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let mut building_energy = 0.0;
    answer(
        &release,
        lat,
        lon,
        &Options {
            exact: true,
            source: Vec::new(),
            piece: None,
            surroundings: None,
            address: false,
        },
        &mut |update| {
            let layer = update
                .layers
                .iter()
                .find(|layer| layer.layer == Layer::Building)
                .unwrap();
            building_energy = layer.energy[0];
            Ok(())
        },
    )
    .unwrap();
    assert!(building_energy > 0.0);
    std::fs::remove_dir_all(&root).unwrap();
}

/// Many point sources, far more than the proven rule's per-call limit: the sampled rest keeps
/// the answer within 0.05 dB of exact with a fraction of the evaluations, identically every time.
#[test]
fn the_sampled_answer_is_within_a_twentieth_of_a_decibel_and_reproducible() {
    let root = release_root("sampled");
    let steps_per_metre = steps_per_metre();
    // 6,000 points on a spiral 20 m to 2.9 km out, levels varying by 20 dB.
    let pieces: Vec<Piece> = (0..6_000)
        .map(|i| {
            let f = f64::from(i);
            let radius = 20.0 * (2_900.0f64 / 20.0).powf(f / 6_000.0);
            let angle = f * 2.399_963;
            let point = [
                (radius * angle.cos() * steps_per_metre).round() as i16,
                (radius * angle.sin() * steps_per_metre).round() as i16,
            ];
            Piece {
                ends: [point, point],
                attribute: (i % 4) as u32,
            }
        })
        .collect();
    let attributes: Vec<Attribute> = (0..4)
        .map(|level| Attribute {
            layer: Layer::Industry,
            height_m: 2.0,
            ground_percent: 50,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            group_key: 10 + level,
            emission: [[70.0 + 20.0 * level as f64 / 3.0; BANDS]; PERIODS],
            display: vec![serde_json::Value::from("point")],
        })
        .collect();
    write_tiles(
        &root.join("2026"),
        Kind::Sources,
        &[(TILE, encode(&pieces, &attributes, &[]))],
    )
    .unwrap();
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let industry = |exact: bool| {
        let (lat, lon) = TILE.centre().to_degrees();
        let mut last = None;
        answer(
            &release,
            lat,
            lon,
            &Options {
                exact,
                source: Vec::new(),
                piece: None,
                surroundings: None,
                address: false,
            },
            &mut |update| {
                let layer = update
                    .layers
                    .iter()
                    .find(|layer| layer.layer == Layer::Industry)
                    .unwrap();
                last = Some((layer.energy, layer.evaluated, layer.candidates));
                Ok(())
            },
        )
        .unwrap();
        last.unwrap()
    };
    let (exact, exact_count, candidates) = industry(true);
    let (sampled, sampled_count, sampled_candidates) = industry(false);
    assert_eq!(
        (exact_count, candidates, sampled_candidates),
        (6_000, 6_000, 6_000)
    );
    assert!(sampled_count < exact_count / 2, "{sampled_count} evaluated");
    for period in 0..PERIODS {
        let difference = 10.0 * (sampled[period] / exact[period]).log10();
        assert!(difference.abs() <= 0.05, "period {period}: {difference} dB");
    }
    assert_eq!(
        industry(false).0,
        sampled,
        "the same click, the same sample"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Weak low points and a few strong high ones: the sample draws mostly the weak ones, and its
/// spectrum weighs each drawn piece as the estimate does, so the loudness of the fast answer is the
/// exact one's (unweighted, the high band took 99 % of the spectrum: 7.2 sone for 11.9).
#[test]
fn a_sampled_layer_sounds_as_the_exact_one() {
    let root = release_root("sampled-spectrum");
    let steps_per_metre = steps_per_metre();
    let pieces: Vec<Piece> = (0..6_060)
        .map(|i| {
            let f = f64::from(i);
            let radius = 20.0 * (2_900.0f64 / 20.0).powf(f / 6_060.0);
            let angle = f * 2.399_963;
            let point = [
                (radius * angle.cos() * steps_per_metre).round() as i16,
                (radius * angle.sin() * steps_per_metre).round() as i16,
            ];
            Piece {
                ends: [point, point],
                attribute: u32::from(i % 101 == 0),
            }
        })
        .collect();
    // Band 0 is 63 Hz, band 4 is 1 kHz; the weak points' A-weighted energy (63 Hz, -26.2 dB)
    // equals the strong ones' over the hundredfold count.
    let band = |index: usize, level: f64| {
        let mut bands = [0.0; BANDS];
        bands[index] = level;
        [bands; PERIODS]
    };
    let attributes: Vec<Attribute> = [band(0, 106.2), band(4, 100.0)]
        .into_iter()
        .enumerate()
        .map(|(k, emission)| Attribute {
            layer: Layer::Industry,
            height_m: 2.0,
            ground_percent: 50,
            platform_half_width_m: 0.0,
            exclusion_radius_m: 0.0,
            footprint_id: 0,
            group_key: 20 + k as u64,
            emission,
            display: vec![serde_json::Value::from("point")],
        })
        .collect();
    write_tiles(
        &root.join("2026"),
        Kind::Sources,
        &[(TILE, encode(&pieces, &attributes, &[]))],
    )
    .unwrap();
    tiles::mark_year_complete(
        &root.join("2026"),
        br#"{"year":"2026","as_of":"2026-10-31"}"#,
        "test",
    )
    .unwrap();
    let release = Release::open(&root, "2026").unwrap();
    let sone = |exact: bool| {
        let (lat, lon) = TILE.centre().to_degrees();
        let mut last = None;
        answer(
            &release,
            lat,
            lon,
            &Options {
                exact,
                source: Vec::new(),
                piece: None,
                surroundings: None,
                address: false,
            },
            &mut |update| {
                last = update.loudness.as_ref().map(|loudness| loudness.nden_sone);
                Ok(())
            },
        )
        .unwrap();
        last.expect("a final loudness")
    };
    let (exact, sampled) = (sone(true), sone(false));
    assert!(
        (sampled / exact - 1.0).abs() < 0.05,
        "sampled {sampled:.2} sone, exact {exact:.2}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_incomplete_release_is_never_served() {
    let root = release_root("incomplete");
    assert!(Release::open(&root, "2026").is_err());
    std::fs::remove_dir_all(&root).unwrap();
}
