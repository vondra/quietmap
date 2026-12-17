//! The shares' tests: they add up to the loudness, split equal sources equally and give a rare
//! loud pass less than its energy.

use super::*;
use crate::distribution::Distribution;
use crate::loudness::{LayerSound, NO_FLIGHTS, curves, loudness};
use crate::percentiles::tests::{contributor, selection};
use crate::percentiles::{Group, Passes, Resolution, Weather, click_lines, distributions_of};
use physics::bands::{BANDS, energy};

/// A road's received A-weighted octave energies at 50 km/h (relative).
const ROAD_SHAPE: [f64; BANDS] = [0.002, 0.03, 0.09, 0.28, 0.42, 0.18, 0.03, 0.004];

fn road_curves() -> [Curve; PERIODS] {
    let road = LayerSound {
        layer: Layer::Road,
        energy: [energy(60.0); PERIODS],
        spectrum: [ROAD_SHAPE; PERIODS],
    };
    curves(&[road], &NO_FLIGHTS)
}

/// A line of passes at `mean_db` with `lambda` emitters within its distance.
fn passes(weather: &Weather, mean_db: f64, lambda: f64) -> Line {
    let mean = [energy(mean_db); PERIODS];
    Line::at_lambda(weather, (mean, [lambda; PERIODS]))
}

fn weather_of(mean_db: f64) -> Weather {
    let mut weather = Weather::default();
    let mean = [energy(mean_db); PERIODS];
    weather.add(&mean, &[mean; 2]);
    weather
}

/// The loudness of `lines` over `steady` as the level distributions give it (Nden).
fn nden(lines: &[Line], steady: [f64; PERIODS], curves: &[Curve; PERIODS]) -> f64 {
    let distributions: [Distribution; PERIODS] = distributions_of(lines, steady, Resolution::CLICK);
    loudness(&distributions, curves).nden_sone
}

/// Steady sources and passes together: the shares add up to the loudness of the moments they
/// split (the floor added first here, last in the distributions: a bin's rounding apart).
#[test]
fn shares_add_up_to_the_loudness() {
    let curves = road_curves();
    let (near, far) = (weather_of(55.0), weather_of(50.0));
    let lines = [passes(&near, 55.0, 0.05), passes(&far, 50.0, 0.3)];
    let steady = [
        [energy(45.0); PERIODS],
        [energy(40.0); PERIODS],
        [0.0; PERIODS],
        [0.0; PERIODS],
    ];
    let shares = loudness_shares(&lines, &[2, 3], &steady, &curves, Resolution::CLICK.bin_db);
    let summed: f64 = shares.iter().sum();
    let whole = nden(&lines, [energy(45.0) + energy(40.0); PERIODS], &curves);
    assert!((summed / whole - 1.0).abs() < 0.005, "{summed} {whole}");
    assert!(shares.iter().all(|&share| share > 0.0), "{shares:?}");
}

/// Two equal steady sources share every moment equally; a line alone makes all of it.
#[test]
fn equal_sources_share_equally_and_one_alone_takes_all() {
    let curves = road_curves();
    let steady = [[energy(50.0); PERIODS], [energy(50.0); PERIODS]];
    let shares = loudness_shares(&[], &[], &steady, &curves, Resolution::CLICK.bin_db);
    assert!((shares[0] / shares[1] - 1.0).abs() < 1e-12, "{shares:?}");
    let weather = weather_of(55.0);
    let alone = [passes(&weather, 55.0, 0.05)];
    let shares = loudness_shares(
        &alone,
        &[0],
        &[[0.0; PERIODS]],
        &curves,
        Resolution::CLICK.bin_db,
    );
    let whole = nden(&alone, [0.0; PERIODS], &curves);
    assert!(
        (shares[0] / whole - 1.0).abs() < 1e-9,
        "{} {whole}",
        shares[0]
    );
}

/// A train an hour, loud while it passes, beside a steady road of the same energy: the train
/// makes far less of the loudness than of the energy, the road far more than half.
#[test]
fn a_rare_loud_pass_takes_less_than_its_energy() {
    let curves = road_curves();
    let weather = weather_of(55.0);
    let train = [passes(&weather, 55.0, 0.01)];
    let shares = loudness_shares(
        &train,
        &[0],
        &[[0.0; PERIODS], [energy(55.0); PERIODS]],
        &curves,
        Resolution::CLICK.bin_db,
    );
    let train_part = shares[0] / (shares[0] + shares[1]);
    assert!(train_part > 0.0 && train_part < 0.3, "{train_part}");
}

/// Passes, rare and frequent, and church bells sounding 2 % of the day, with nothing steady: the
/// shares split exactly the moments the distributions build (the same lines in the same order),
/// up to the loudness of a bin merged across the weather states.
#[test]
fn shares_split_exactly_the_moments_of_the_distributions() {
    let curves = road_curves();
    let (near, far) = (weather_of(55.0), weather_of(50.0));
    let bells = contributor(7, Layer::Building, 50.0, 80.0);
    let fields = serde_json::json!({"events_per_day": [36.0, 4.0, 0.0], "duty": [0.02, 0.01, 0.0]});
    let lines = [
        passes(&near, 55.0, 0.05),
        passes(&far, 50.0, 0.3),
        Line::of(&bells.group(), &Passes::read(bells.layer, &fields)).expect("an event line"),
    ];
    let shares = loudness_shares(
        &lines,
        &[0, 1, 2],
        &[[0.0; PERIODS]; 3],
        &curves,
        Resolution::CLICK.bin_db,
    );
    let summed: f64 = shares.iter().sum();
    let whole = nden(&lines, [0.0; PERIODS], &curves);
    assert!((summed / whole - 1.0).abs() < 1e-4, "{summed} {whole}");
}

/// The list's rows: a listed road with its traffic (a line), a listed steady site, a road the
/// list leaves out (the rest) and the flights (the aircraft row): each part once, adding up to 1.
#[test]
fn every_line_and_every_steady_part_has_one_row() {
    let curves = road_curves();
    let road = contributor(1, Layer::Road, 50.0, 40.0);
    let site = contributor(2, Layer::Industry, 45.0, 200.0);
    let unlisted = contributor(3, Layer::Road, 40.0, 300.0);
    let mut aircraft = LayerSelection::new(Layer::Aircraft);
    aircraft.energy = [energy(42.0); PERIODS];
    let selections = [
        selection(Layer::Road, vec![road.clone(), unlisted]),
        selection(Layer::Industry, vec![site.clone()]),
        aircraft,
    ];
    let traffic = |c: &Group| {
        Ok(if c.key == 1 {
            serde_json::json!({"aadt_light": 3000.0, "speed_kmh": 50.0, "road_class": "secondary"})
        } else {
            serde_json::Value::Null
        })
    };
    let mut flights = crate::aircraft::FlightPasses::default();
    for period in 0..PERIODS {
        flights.add_pass(period, energy(42.0), 0.03);
    }
    let flight_lines = Line::flight_passes(&flights);
    let passes = |c: &Group| traffic(c).map(|fields| Passes::read(c.layer, &fields));
    let (lines, remainder) = click_lines(&selections, &flight_lines, &passes).unwrap();
    let shares = row_shares(
        &selections,
        &[&road, &site],
        (&lines, remainder),
        &curves,
        Resolution::CLICK.bin_db,
    );
    let total: f64 = shares.listed.iter().sum::<f64>() + shares.aircraft + shares.rest;
    assert!((total - 1.0).abs() < 1e-12, "{shares:?}");
    assert!(shares.listed.iter().all(|&share| share > 0.0), "{shares:?}");
    assert!(shares.aircraft > 0.0 && shares.rest > 0.0, "{shares:?}");
    // The road is the loudest by far: the largest share.
    assert!(
        shares.listed[0] > shares.listed[1] && shares.listed[0] > shares.rest,
        "{shares:?}"
    );
}
