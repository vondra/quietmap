//! Tests of Nden: a steady sound, a sound's duration, the map's weather, a source alone.

use super::*;
use crate::percentiles::Weather;

fn layer(kind: Layer, energy_db: f64, shape: [f64; BANDS]) -> LayerSound {
    LayerSound {
        layer: kind,
        energy: [energy(energy_db); PERIODS],
        spectrum: [shape; PERIODS],
    }
}

const NONE: FlightSound = NO_FLIGHTS;
/// A road's received A-weighted octave energies at 50 km/h (relative).
const ROAD_SHAPE: [f64; BANDS] = [0.002, 0.03, 0.09, 0.28, 0.42, 0.18, 0.03, 0.004];

/// Every period at `levels` (dB with their shares of the time).
fn spread(levels: &[(f64, f64)]) -> [Distribution; PERIODS] {
    std::array::from_fn(|_| Distribution::of_levels(levels))
}

fn road_curves() -> [Curve; PERIODS] {
    curves(&[layer(Layer::Road, 60.0, ROAD_SHAPE)], &NONE)
}

/// A steady road's loudness grows by about 2x per 10 dB; silence and a shape-less layer give 0;
/// an aircraft's distant rumble sounds less loud than a road at the same level (its energy sits
/// low, where the ear is deaf); flights without a spectral class keep their layer's shape.
#[test]
fn loudness_doubles_per_ten_decibels_of_a_steady_sound() {
    let road = road_curves();
    let at = |db: f64| loudness(&spread(&[(db, 1.0)]), &road).mean_sone[0];
    let ratio = at(70.0) / at(60.0);
    assert!((1.8..2.3).contains(&ratio), "{ratio}");
    assert!((10.0..30.0).contains(&at(65.0)), "{}", at(65.0));
    assert_eq!(
        loudness(&spread(&[(f64::NEG_INFINITY, 1.0)]), &road).mean_sone[0],
        0.0
    );
    let shapeless = curves(&[layer(Layer::Road, 60.0, [0.0; BANDS])], &NONE);
    assert_eq!(
        loudness(&spread(&[(65.0, 1.0)]), &shapeless).mean_sone[0],
        0.0
    );
    let mut rumble = [0.0; CLASS_THIRDS];
    for (n, level) in rumble.iter_mut().enumerate() {
        *level = 80.0 - 4.0 * n as f64;
    }
    let flights = FlightSound {
        energy: [energy(60.0); PERIODS],
        spectrum_db: Some(rumble),
    };
    let aircraft = curves(&[layer(Layer::Aircraft, 60.0, [0.0; BANDS])], &flights);
    let heard = loudness(&spread(&[(65.0, 1.0)]), &aircraft).mean_sone[0];
    assert!(heard > 0.0 && heard < at(65.0), "{heard} {}", at(65.0));
    // A helipad: its loudest flight has no spectral class, so the layer keeps its own shape.
    let unclassed = FlightSound {
        energy: [energy(60.0); PERIODS],
        spectrum_db: None,
    };
    let helipad = [layer(Layer::Aircraft, 60.0, ROAD_SHAPE)];
    let with_flights = loudness(&spread(&[(65.0, 1.0)]), &curves(&helipad, &unclassed));
    assert!(with_flights.mean_sone[0] > 0.0);
    assert_eq!(
        with_flights,
        loudness(&spread(&[(65.0, 1.0)]), &curves(&helipad, &NONE))
    );
}

/// A sound counts by how long it lasts: heard half of each period it reads half its steady
/// loudness, where its energy average sits only 3 dB down; a pass loud for a hundredth of the
/// time adds a hundredth of its loudness. Nden weighs the periods over their hours with the
/// evening's 5 dB and the night's 10 dB added first: a sound in the day alone reads half its
/// day.
#[test]
fn loudness_counts_how_long_a_sound_lasts() {
    let road = road_curves();
    let steady = loudness(&spread(&[(60.0, 1.0)]), &road);
    let half = loudness(&spread(&[(60.0, 0.5), (f64::NEG_INFINITY, 0.5)]), &road);
    assert!((half.mean_sone[0] / steady.mean_sone[0] - 0.5).abs() < 1e-9);
    let rare = loudness(&spread(&[(40.0, 0.99), (80.0, 0.01)]), &road).mean_sone[0];
    let expected = 0.99 * road[0].at(40.0) + 0.01 * road[0].at(80.0);
    assert!((rare - expected).abs() < 1e-9 * expected);
    let day_only = [
        Distribution::of_levels(&[(60.0, 1.0)]),
        Distribution::of_levels(&[(f64::NEG_INFINITY, 1.0)]),
        Distribution::of_levels(&[(f64::NEG_INFINITY, 1.0)]),
    ];
    let day = loudness(&day_only, &road);
    assert!((day.nden_sone - day.mean_sone[0] / 2.0).abs() < 1e-9);
    let night_only = [
        Distribution::of_levels(&[(f64::NEG_INFINITY, 1.0)]),
        Distribution::of_levels(&[(f64::NEG_INFINITY, 1.0)]),
        Distribution::of_levels(&[(60.0, 1.0)]),
    ];
    let night = loudness(&night_only, &road).nden_sone;
    assert!((night - road[2].at(70.0) / 3.0).abs() < 1e-9);
}

/// Infrequent favourable propagation must not become a moderate hum over half the day.
#[test]
fn map_weather_keeps_infrequent_favourable_sound_within_one_phon() {
    use crate::percentiles::tests::contributor;
    let road = road_curves();
    for share in [0.2, 0.3, 0.4, 0.6, 0.7, 0.8] {
        let (calm, favourable) = (energy(35.0), energy(55.0));
        let mean = calm + share * (favourable - calm);
        let mut source = contributor(1, Layer::Industry, 0.0, 300.0);
        source.energy = [mean; PERIODS];
        source.weather = Weather::default();
        source
            .weather
            .add(&source.energy, &[[calm; PERIODS], [favourable; PERIODS]]);
        let line = Line::of(
            &source.group(),
            &Passes::read(source.layer, &serde_json::Value::Null),
        )
        .unwrap();
        let at = |resolution| {
            let distributions = crate::percentiles::distributions_of(
                std::slice::from_ref(&line),
                [0.0; PERIODS],
                resolution,
            );
            loudness(&distributions, &road).nden_sone
        };
        let difference = 10.0 * (at(Resolution::MAP) / at(Resolution::CLICK)).log2();
        assert!(
            difference.abs() <= 1.0,
            "favourable share {share}: {difference} phon"
        );
    }
}

/// A source alone: steady, its loudness at its level all day; a car every half hour 4 m away
/// far under its steady self though its energy is the same; over a steady floor, the floor's
/// loudness at least.
#[test]
fn a_source_alone_reads_its_own_nden() {
    let road = road_curves();
    let steady = own_nden(None, [energy(50.0); PERIODS], &road);
    let expected =
        (12.0 * road[0].at(50.0) + 4.0 * road[1].at(55.0) + 8.0 * road[2].at(60.0)) / 24.0;
    assert!((steady - expected).abs() < 1e-9);
    let weather = Weather::default();
    let lane =
        crate::percentiles::Line::at_lambda(&weather, ([energy(50.0); PERIODS], [1e-3; PERIODS]));
    let rare = own_nden(Some(&lane), [0.0; PERIODS], &road);
    assert!(rare > 0.0 && rare < 0.5 * steady, "{rare} {steady}");
    let over_floor = own_nden(Some(&lane), [energy(45.0); PERIODS], &road);
    assert!(over_floor > own_nden(None, [energy(45.0); PERIODS], &road));
}

/// One day-only industry duty row (duty 0.1985640100125751, mean 1985.640100125751, octave
/// shape of `road_curves`, ten identical weather states) must accumulate per-state loudness in
/// state order so its printed row Nden rounds to 0.305 sone rather than 0.304 sone.
#[test]
fn standalone_day_only_duty_row_matches_unmerged_weather_accumulation() {
    use crate::percentiles::tests::contributor;
    use crate::rows::{Row, score_rows};
    use serde_json::json;
    use std::collections::HashMap;

    let duty = 0.198_564_010_012_575_1;
    let mean = 1_985.640_100_125_751;
    let mut part = contributor(1, Layer::Industry, 0.0, 50.0);
    part.energy = [mean, 0.0, 0.0];
    part.weather = Weather::default();
    let display = json!({"duty": [duty, 0.0, 0.0]});
    let passes = Passes::read(Layer::Industry, &display);
    let line = Line::of(&part.group(), &passes).expect("duty industry produces a Line");

    let ind_curves = curves(
        &[LayerSound {
            layer: Layer::Industry,
            energy: [mean, 0.0, 0.0],
            spectrum: [ROAD_SHAPE; PERIODS],
        }],
        &NONE,
    );
    let mut rows = vec![Row::of(part)];
    let displays = HashMap::from([(1, display)]);
    score_rows(&mut rows, &displays, &|_| &ind_curves);
    let raw = rows[0].nden_sone.unwrap();
    let printed = (raw * 1000.0).round() / 1000.0;
    assert_eq!(
        printed, 0.305,
        "day-only industry duty row must print 0.305 sone, got {printed:.3} (raw {raw:.17})"
    );

    let mut visits = 0usize;
    line.own_levels(0, 0.0, &mut |_, _| visits += 1);
    assert_eq!(
        visits,
        crate::percentiles::WEATHER_STATES,
        "own_levels must visit each weather state separately"
    );
}
