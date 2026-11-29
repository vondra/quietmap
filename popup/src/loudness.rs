//! How loud the click sounds, on Zwicker's loudness scale (ISO 532-1, sone: twice the sone sound
//! twice as loud; a quiet room is about 1 sone, a busy street 20 to 40): Nden, the mean over the
//! day of how loud every moment is (each period's level distribution, `crate::percentiles`), so a
//! sound counts by how loud it is and how long it lasts, and a rare loud pass weighs little where
//! Lden's energy lets it lead (owner 2026-10-08); the evening's 5 dB and the night's 10 dB are
//! added to the level first, as Lden adds them, and the periods weigh their hours. A moment's
//! spectrum is the period's received one: every ground layer's octave bands as its evaluated
//! pieces arrive (A-weighted, unweighted again, each octave shared by its thirds), the flights' as
//! the loudest flight's spectral classes at its slant distance through the place's air, each scaled
//! to its layer's energy, set to the moment's level and taken as steady. A source alone is
//! measured the same way: its own Nden ranks it in the list.

use crate::distribution::Distribution;
use crate::evaluate::Bands;
use crate::percentiles::{Group, Line, Passes, Resolution, layered_distributions, place_lines};
use crate::selection::LayerSelection;
use physics::bands::{
    A_WEIGHTING_DB as OCTAVE_A_DB, BANDS, PERIOD_HOURS, PERIOD_PENALTY_DB, PERIODS, energy,
};
use physics::doc29::atmosphere::THIRD_OCTAVES as CLASS_THIRDS;
use physics::loudness::{A_WEIGHTING_DB, OCTAVE_START, THIRD_OCTAVES, zwicker_loudness_sone};
use std::sync::OnceLock;
use tiles::sources::Layer;

/// The mean loudness of each period as it sounds and Nden, the day's with the evening and night
/// penalties (sone; 0 for silence).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    pub mean_sone: [f64; PERIODS],
    pub nden_sone: f64,
}

/// The heard flights: their A-weighted energy per period and their spectrum's shape (unweighted
/// third-octave levels from 50 Hz, dB up to a constant).
pub struct FlightSound {
    pub energy: [f64; PERIODS],
    pub spectrum_db: Option<[f64; CLASS_THIRDS]>,
}

/// No flights heard: a ground layer's own sound.
pub const NO_FLIGHTS: FlightSound = FlightSound {
    energy: [0.0; PERIODS],
    spectrum_db: None,
};

/// A layer's received sound: its energy per period and its spectrum's shape (A-weighted octave
/// band energies per period at any scale).
#[derive(Clone, Copy)]
pub struct LayerSound {
    pub layer: Layer,
    pub energy: [f64; PERIODS],
    pub spectrum: Bands,
}

/// The sound of a click's layers: each one's answer energy and evaluated spectrum.
pub fn layer_sounds(selections: &[LayerSelection]) -> Vec<LayerSound> {
    selections
        .iter()
        .map(|selection| LayerSound {
            layer: selection.layer,
            energy: selection.answer_energy(),
            spectrum: selection.spectrum,
        })
        .collect()
}

/// Loudness is tabled at whole decibels over this span of A-weighted levels (dB).
pub const CURVE_LOW_DB: f64 = -30.0;
pub const CURVE_HIGH_DB: f64 = 160.0;

/// One period's loudness by A-weighted level: its received spectrum set to each whole decibel,
/// interpolated between; each whole decibel's loudness computed when first read (a place's levels
/// visit a few dozen of the 191).
pub struct Curve {
    /// The spectrum's third-octave levels set to an A-weighted level of 0 dB (`-inf` silent);
    /// `None` for a spectrum without energy.
    shape_db: Option<[f64; THIRD_OCTAVES]>,
    values: OnceLock<Vec<OnceLock<f64>>>,
}

impl Curve {
    fn new(thirds: &[f64; THIRD_OCTAVES]) -> Self {
        let a_weighted: f64 = thirds
            .iter()
            .zip(A_WEIGHTING_DB)
            .map(|(value, weight)| value * energy(weight))
            .sum();
        Curve {
            shape_db: (a_weighted > 0.0).then(|| {
                thirds.map(|value| {
                    if value > 0.0 {
                        10.0 * (value / a_weighted).log10()
                    } else {
                        f64::NEG_INFINITY
                    }
                })
            }),
            values: OnceLock::new(),
        }
    }

    /// The spectrum's third-octave levels at an A-weighted 0 dB (`-inf` silent), or none.
    pub fn shape_db(&self) -> Option<&[f64; THIRD_OCTAVES]> {
        self.shape_db.as_ref()
    }

    /// The loudness (sone) at the curve's `step`th whole decibel.
    fn value(&self, step: usize) -> f64 {
        let values = self.values.get_or_init(|| {
            let steps = (CURVE_HIGH_DB - CURVE_LOW_DB) as usize;
            (0..=steps).map(|_| OnceLock::new()).collect()
        });
        *values[step].get_or_init(|| {
            self.shape_db.map_or(0.0, |shape| {
                let level_db = CURVE_LOW_DB + step as f64;
                zwicker_loudness_sone(&shape.map(|db| db + level_db))
            })
        })
    }

    /// The loudness (sone) at `level_db`.
    pub fn at(&self, level_db: f64) -> f64 {
        let last = (CURVE_HIGH_DB - CURVE_LOW_DB) as usize;
        let position = (level_db - CURVE_LOW_DB).clamp(0.0, last as f64);
        let below = (position.floor() as usize).min(last - 1);
        let (low, high) = (self.value(below), self.value(below + 1));
        low + (high - low) * (position - below as f64)
    }
}

/// Each period's loudness curve of the received spectrum of `layers` and the flights.
pub fn curves(layers: &[LayerSound], flights: &FlightSound) -> [Curve; PERIODS] {
    std::array::from_fn(|period| Curve::new(&unweighted_thirds(layers, flights, period)))
}

/// Each layer's own curves, its received spectrum alone (the flights' for the aircraft layer): a
/// source alone sounds as its layer does, not as the place.
pub fn layer_curves(
    layers: &[LayerSound],
    flights: &FlightSound,
) -> Vec<(Layer, [Curve; PERIODS])> {
    layers
        .iter()
        .map(|layer| {
            let own = if layer.layer == Layer::Aircraft {
                flights
            } else {
                &NO_FLIGHTS
            };
            (layer.layer, curves(std::slice::from_ref(layer), own))
        })
        .collect()
}

/// The loudness of a place and of each of its layers alone (Nden, `None` for a layer without
/// energy): each layer's source `groups`' lines chosen against its own energy (a railway beside a
/// motorway keeps its passes), the flights' line the aircraft layer's, over the rest of its energy
/// held steady, on its own curves; the place's of all of them together, the layers independent at
/// every moment (`layered_distributions`), on its curves; and the place's distributions.
pub fn place_loudness(
    groups: &[Group],
    layers: &[LayerSound],
    (curves, layer_curves): (&[Curve; PERIODS], &[(Layer, [Curve; PERIODS])]),
    flights: &[Line],
    passes: &dyn Fn(&Group) -> Result<Passes, String>,
    resolution: Resolution,
) -> Result<PlaceLoudness, String> {
    let placed = place_layers(groups, layers, flights, passes)?;
    Ok(layers_loudness(
        &placed,
        layers,
        (curves, layer_curves),
        resolution,
    ))
}

/// The loudness of a place of `placed` layers (each its lines over its steady energy; `layers` their
/// sounds) and of each of them alone ([`place_loudness`]'s second half).
pub fn layers_loudness(
    placed: &[PlacedLayer],
    layers: &[LayerSound],
    (curves, layer_curves): (&[Curve; PERIODS], &[(Layer, [Curve; PERIODS])]),
    resolution: Resolution,
) -> PlaceLoudness {
    let views: Vec<(&[Line], [f64; PERIODS])> = (placed.iter())
        .map(|(lines, steady)| (&lines[..], *steady))
        .collect();
    let (each, distributions) = layered_distributions(&views, resolution);
    let own = (layers.iter().zip(layer_curves).zip(&each))
        .map(|((layer, (_, curves)), distributions)| {
            let heard = layer.energy.iter().any(|&energy| energy > 0.0);
            (
                layer.layer,
                heard.then(|| loudness(distributions, curves).nden_sone),
            )
        })
        .collect();
    PlaceLoudness {
        place: loudness(&distributions, curves),
        distributions,
        layers: own,
    }
}

/// A layer's lines over the rest of its energy per period, held steady.
pub type PlacedLayer = (Vec<Line>, [f64; PERIODS]);

/// Each of `layers`' lines over the rest of its energy held steady ([`place_loudness`]'s first
/// half).
pub fn place_layers(
    groups: &[Group],
    layers: &[LayerSound],
    flights: &[Line],
    passes: &dyn Fn(&Group) -> Result<Passes, String>,
) -> Result<Vec<PlacedLayer>, String> {
    (layers.iter())
        .map(|layer| {
            let own = (groups.iter())
                .filter(|group| group.layer == layer.layer)
                .copied();
            let heard = match layer.layer {
                Layer::Aircraft => flights,
                _ => &[],
            };
            place_lines(own, layer.energy, heard, passes)
        })
        .collect()
}

/// A place's loudness, its distributions and each layer's own Nden ([`place_loudness`]).
pub struct PlaceLoudness {
    pub place: Loudness,
    pub distributions: [Distribution; PERIODS],
    pub layers: Vec<(Layer, Option<f64>)>,
}

/// Nden of per-period means taken with the penalties: the periods over their hours.
pub(crate) fn day(penalised: [f64; PERIODS]) -> f64 {
    (0..PERIODS)
        .map(|period| PERIOD_HOURS[period] * penalised[period])
        .sum::<f64>()
        / 24.0
}

/// The click's loudness from its level distributions: one pass per period over occupied bins so
/// each bin's logarithm is taken once while keeping both sums in identical order.
pub fn loudness(distributions: &[Distribution; PERIODS], curves: &[Curve; PERIODS]) -> Loudness {
    let mut mean_sone = [0.0; PERIODS];
    let mut penalised = [0.0; PERIODS];
    for period in 0..PERIODS {
        let curve = &curves[period];
        let penalty = PERIOD_PENALTY_DB[period];
        let (mut unpen, mut pen) = (0.0, 0.0);
        for (level, share) in distributions[period].levels() {
            unpen += share * curve.at(level);
            pen += share * curve.at(level + penalty);
        }
        mean_sone[period] = unpen;
        penalised[period] = pen;
    }
    Loudness {
        mean_sone,
        nden_sone: day(penalised),
    }
}

/// A source alone, its `line` over a steady `floor` per period (the floor alone without a line):
/// its Nden.
pub fn own_nden(line: Option<&Line>, floor: [f64; PERIODS], curves: &[Curve; PERIODS]) -> f64 {
    day(std::array::from_fn(|period| {
        let penalty = PERIOD_PENALTY_DB[period];
        let eval = |level: f64, share: f64| share * curves[period].at(level + penalty);
        match line {
            Some(line) => line.own_period_sum(period, floor[period], eval),
            None if floor[period] > 0.0 => eval(10.0 * floor[period].log10(), 1.0),
            None => 0.0,
        }
    }))
}

/// The unweighted third-octave energies (linear, 25 Hz to 12.5 kHz) of one period of `layers` at
/// their energies, and the flights.
fn unweighted_thirds(
    layers: &[LayerSound],
    flights: &FlightSound,
    period: usize,
) -> [f64; THIRD_OCTAVES] {
    let mut thirds = [0.0; THIRD_OCTAVES];
    for sound in layers {
        let mut layer = sound.energy[period];
        // The flights leave the layer's shape for their own spectrum (none in a ground layer's own
        // curves).
        if sound.layer == Layer::Aircraft && flights.spectrum_db.is_some() {
            layer -= flights.energy[period];
        }
        let shape = &sound.spectrum[period];
        let sum: f64 = shape.iter().sum();
        if layer <= 0.0 || sum <= 0.0 {
            continue;
        }
        for band in 0..BANDS {
            let unweighted = layer * shape[band] / sum / energy(OCTAVE_A_DB[band]);
            for third in 0..3 {
                thirds[OCTAVE_START - 1 + 3 * band + third] += unweighted / 3.0;
            }
        }
    }
    if let (Some(spectrum), true) = (flights.spectrum_db, flights.energy[period] > 0.0) {
        let a_weighted: f64 = (0..CLASS_THIRDS)
            .map(|n| energy(spectrum[n] + A_WEIGHTING_DB[n + OCTAVE_START - 1]))
            .sum();
        for n in 0..CLASS_THIRDS {
            thirds[n + OCTAVE_START - 1] +=
                flights.energy[period] * energy(spectrum[n]) / a_weighted;
        }
    }
    thirds
}

#[cfg(test)]
mod tests {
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
        let lane = crate::percentiles::Line::at_lambda(
            &weather,
            ([energy(50.0); PERIODS], [1e-3; PERIODS]),
        );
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
}
