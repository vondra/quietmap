//! How the level of a click spreads over each period: the share of the time at each level, from
//! which come the levels exceeded 5, 10, 50 and 90 % of the time (L5, L10, L50, L90) and the mean
//! loudness ([`crate::loudness`]). Every contributor is a line of emitters of Kurze's statistics
//! (`physics::percentile`) at its own lambda = (emitters per metre) x (its distance): vehicles on
//! a road (the daily flow over the period's share and hours, over the speed), trains on a track
//! (the period's trains over its hours, over the speed), airport movements on an aeroway (at taxi
//! speed). The flights heard and the runways' rolls are streams of passes of one level each, a
//! Poisson number in progress (`crate::aircraft::FlightPasses`); events (church
//! bells) on for their duty, the share of the period they sound, at their mean over it; industry,
//! buildings, ships and the unlisted remainder steady at their mean. A road's flow follows the
//! hours of the day within each period (measured hourly profiles: a night's 3 am carries a fifth
//! of its mean), all roads the same hour. The spread is computed, not drawn: for every hour and
//! weather state the steady energy with each line's quantiles added (the lines independent, on a
//! grid of 0.5 dB), averaged over the hours and states. The same traffic tells how a contributor
//! is heard: its passes per hour, and whether at its distance they run together into a steady
//! sound.

use crate::candidates::DisplayRef;
use crate::distribution::{Distribution, LineValues, line_values, pass_values};
use crate::selection::LayerSelection;
use physics::bands::{PERIOD_HOURS, PERIODS};
use physics::percentile::relative_intensity;
use rayon::prelude::*;
use tiles::sources::Layer;

mod lines;
mod traffic;
mod weather;
pub(crate) use lines::at_mean_flow;
pub use lines::{
    FLUCTUATING_SHARE_MIN, Group, HELD_EXCEEDED, HELD_SHARE, HOLDS_MEAN_LAMBDA, Line, LineParts,
    PASSES_HOLD_MEAN, click_lines, place_lines,
};
use traffic::lambda;
pub use traffic::{Heard, Passes, hour_factor, hour_groups, passes_at, passes_at_with};
pub(crate) use weather::favourable_share;
use weather::weather_means;
pub use weather::{WEATHER_STATES, Weather, merge_close_states};

/// The levels (dB, `-inf` silent) exceeded 5, 10, 50 and 90 % of the time per period.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Percentiles {
    pub l5: [f64; PERIODS],
    pub l10: [f64; PERIODS],
    pub l50: [f64; PERIODS],
    pub l90: [f64; PERIODS],
}

/// How finely the level distributions are computed: the grid's step (dB) and the hours of a period with a profile
/// (`None` every hour apart; groups of hours by their flow, each at its hours' mean flow).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolution {
    pub bin_db: f64,
    pub hour_groups: Option<[usize; PERIODS]>,
}

impl Resolution {
    /// A click's: 0.5 dB, Nden within 0.09 % of 0.1 dB's at 919 points (measured 2026-10-12).
    pub const CLICK: Resolution = Resolution {
        bin_db: 0.5,
        hour_groups: None,
    };
    /// The map's: 2 dB, the click's weather states, and four, one and three groups of the day's,
    /// evening's and night's hours. Two weather states mixed rare favourable propagation
    /// into too much of the day and overstated loudness in the global sample.
    pub const MAP: Resolution = Resolution {
        bin_db: 2.0,
        hour_groups: Some([4, 1, 3]),
    };
}

/// The distribution of the summed level over each period at `resolution` of `lines` over the
/// `steady` energy: [`layered_distributions`] of one layer.
pub fn distributions_of(
    lines: &[Line],
    steady: [f64; PERIODS],
    resolution: Resolution,
) -> [Distribution; PERIODS] {
    layered_distributions(&[(lines, steady)], resolution).1
}

/// The distribution of the summed level over each period at `resolution` of each of `layers` (its
/// lines over its steady energy) and of all of them together: for every group of hours (the roads'
/// flows follow the hour together) and every weather state (one for every ray of the place), each
/// layer's steady energy with its moving lines added, independent; the place's the layers' added,
/// independent at that moment too (each line once, not again for the place); the groups and states
/// averaged by their shares of the time.
pub fn layered_distributions(
    layers: &[(&[Line], [f64; PERIODS])],
    resolution: Resolution,
) -> (Vec<[Distribution; PERIODS]>, [Distribution; PERIODS]) {
    let follows = |lines: &[Line]| lines.iter().any(|line| line.profile.is_some());
    let profiled = layers.iter().any(|(lines, _)| follows(lines));
    let states = WEATHER_STATES;
    let periods: [(Vec<Distribution>, Distribution); PERIODS] = std::array::from_fn(|p| {
        let (groups, hours) = hour_groups(profiled, p, resolution.hour_groups);
        // A layer none of whose lines follows a profile sounds alike in every group of hours.
        let alike: Vec<Option<States>> = (layers.iter())
            .map(|&(lines, steady)| {
                (!follows(lines))
                    .then(|| layer_states(lines, steady[p], (p, &groups[0]), resolution))
            })
            .collect();
        // Every group of hours apart, in parallel: each layer's distribution in each weather state,
        // and the place's, the layers' added.
        let parts: Vec<GroupPart> = (groups.par_iter())
            .map(|slots| {
                let own: Vec<Option<States>> = (layers.iter().zip(&alike))
                    .map(|(&(lines, steady), alike)| {
                        alike
                            .is_none()
                            .then(|| layer_states(lines, steady[p], (p, slots), resolution))
                    })
                    .collect();
                let wholes = if layers.len() == 1 {
                    None
                } else {
                    let mut unique_keys: Vec<Vec<usize>> = Vec::with_capacity(states);
                    let mut unique_wholes: Vec<Distribution> = Vec::with_capacity(states);
                    let mut by_state = [0usize; WEATHER_STATES];
                    let mut key_buf = Vec::with_capacity(layers.len());
                    for (state, slot) in by_state.iter_mut().enumerate() {
                        key_buf.clear();
                        for (own, alike) in own.iter().zip(&alike) {
                            key_buf.push(own.as_ref().or(alike.as_ref()).unwrap().by_state[state]);
                        }
                        if let Some(idx) = unique_keys.iter().position(|k| k == &key_buf) {
                            *slot = idx;
                            continue;
                        }
                        // What holds steady in every layer at once, then the layers that move.
                        let each = (own.iter().zip(&alike)).map(|(own, alike)| {
                            let st = own.as_ref().or(alike.as_ref()).unwrap();
                            &st.unique[st.by_state[state]]
                        });
                        let (steady, moving): (Vec<_>, Vec<_>) =
                            each.partition(|(_, floor)| floor.is_some());
                        let floor = steady.iter().filter_map(|(_, floor)| *floor).sum::<f64>();
                        let whole = match moving.split_first() {
                            None => Distribution::steady(resolution.bin_db, floor),
                            Some((&(first, _), rest)) => {
                                let base = first.over(floor);
                                rest.iter()
                                    .fold(base, |whole, (layer, _)| whole.with_distribution(layer))
                            }
                        };
                        *slot = unique_wholes.len();
                        unique_keys.push(key_buf.clone());
                        unique_wholes.push(whole);
                    }
                    Some((unique_wholes, by_state))
                };
                (slots.len() as f64 / (hours * states) as f64, own, wholes)
            })
            .collect();
        let mut each: Vec<Distribution> = (alike.iter())
            .map(|alike| {
                let mut mixture = Distribution::empty(resolution.bin_db);
                if let Some(st) = alike {
                    st.add_to(&mut mixture, 1.0 / states as f64);
                }
                mixture
            })
            .collect();
        let mut whole = Distribution::empty(resolution.bin_db);
        for (weight, own, wholes) in &parts {
            for (mixture, own) in each.iter_mut().zip(own) {
                if let Some(st) = own {
                    st.add_to(mixture, *weight);
                }
            }
            if let Some((unique, by_state)) = wholes {
                for &idx in by_state {
                    whole.add_scaled(&unique[idx], *weight);
                }
            }
        }
        if layers.len() == 1 {
            whole = each[0].clone();
        }
        (each, whole)
    });
    let [day, evening, night] = periods;
    let whole = [day.1, evening.1, night.1];
    let each = (day.0.into_iter().zip(evening.0).zip(night.0))
        .map(|((day, evening), night)| [day, evening, night])
        .collect();
    (each, whole)
}

/// Unique distributions across weather states and which unique entry each state maps to.
struct States {
    unique: Vec<(Distribution, Option<f64>)>,
    by_state: [usize; WEATHER_STATES],
}

impl States {
    /// Accumulates all `WEATHER_STATES` in state order so floating-point sums match the unmerged
    /// per-state loop while computing each distinct weather distribution only once.
    fn add_to(&self, mixture: &mut Distribution, weight_per_state: f64) {
        for &idx in &self.by_state {
            mixture.add_scaled(&self.unique[idx].0, weight_per_state);
        }
    }
}

/// A group of hours' share of its period, each layer's states there where they differ from the
/// period's, and the place's unique distributions with their per-state map.
type GroupPart = (
    f64,
    Vec<Option<States>>,
    Option<(Vec<Distribution>, [usize; WEATHER_STATES])>,
);

/// One layer's distributions in the hours `slots` of `period`, one per unique weather state: its
/// `steady` energy with its moving lines added, their shapes shared by the states; where none
/// moves, that energy.
fn layer_states(
    lines: &[Line],
    steady: f64,
    (period, slots): (usize, &[usize]),
    resolution: Resolution,
) -> States {
    let factors: Vec<f64> = (lines.iter())
        .map(|line| {
            line.profile.map_or(1.0, |profile| {
                (slots.iter())
                    .map(|&slot| hour_factor(profile, period, slot))
                    .sum::<f64>()
                    / slots.len() as f64
            })
        })
        .collect();
    let shapes: Vec<Option<Shape>> = (lines.iter().zip(&factors))
        .map(|(line, &factor)| line.shape(period, factor))
        .collect();
    let mut unique: Vec<(Distribution, Option<f64>)> = Vec::with_capacity(WEATHER_STATES);
    let mut unique_means: Vec<Vec<f64>> = Vec::with_capacity(WEATHER_STATES);
    let mut by_state = [0usize; WEATHER_STATES];
    let mut state_means_buf = Vec::with_capacity(lines.len());
    for (state, slot) in by_state.iter_mut().enumerate() {
        state_means_buf.clear();
        state_means_buf.extend(lines.iter().map(|line| line.means[period][state]));
        if let Some(idx) = unique_means.iter().position(|m| m == &state_means_buf) {
            *slot = idx;
            continue;
        }
        let moment = moment(lines, &shapes, (&state_means_buf, &factors), steady, period);
        // What holds steady first: a moving line's quiet moments fall into its bin.
        let sum = match moment.moving.split_first() {
            None => Distribution::steady(resolution.bin_db, moment.floor),
            Some((&(_, values, mean), rest)) => {
                let mut sum = Distribution::from_steady_and_line(
                    resolution.bin_db,
                    moment.floor,
                    (values, mean),
                );
                for &(_, values, mean) in rest {
                    sum = sum.with_line((values, mean));
                }
                sum
            }
        };
        *slot = unique.len();
        unique.push((sum, moment.moving.is_empty().then_some(moment.floor)));
        unique_means.push(state_means_buf.clone());
    }
    States { unique, by_state }
}

/// A line's moving values in hours of a period, relative to its mean then (each weather state
/// scales them by its own): an event's silence and sound, or a sparse line's Kurze quantiles at its
/// lambda then, with its intensity exceeded a thousandth of the time.
pub(crate) struct Shape {
    values: LineValues,
    /// `None` for an event, which moves the level whenever it sounds.
    exceeded: Option<f64>,
}

/// One hour and weather state of a period: the energy that holds steady (`steady` and the lines
/// that hold their mean, each such line's part by its index) and the lines that move the level,
/// with their values relative to their mean and that mean, the events first.
pub(crate) struct Moment<'a> {
    pub floor: f64,
    pub holding: Vec<(usize, f64)>,
    pub moving: Vec<(usize, &'a LineValues, f64)>,
}

/// The moment of `lines` in `period`: their `shapes` then, each line's mean in the moment's
/// weather state and its flow then against the period's mean (`state_means`, `factors`).
pub(crate) fn moment<'a>(
    lines: &[Line],
    shapes: &'a [Option<Shape>],
    (state_means, factors): (&[f64], &[f64]),
    steady: f64,
    period: usize,
) -> Moment<'a> {
    let mut moment = Moment {
        floor: steady,
        holding: Vec::new(),
        moving: Vec::new(),
    };
    let mut held = Vec::new();
    for (index, (line, shape)) in lines.iter().zip(shapes).enumerate() {
        let mean = state_means[index] * factors[index];
        if line.energy[period] <= 0.0 || mean <= 0.0 {
            continue;
        }
        match shape {
            Some(Shape {
                values,
                exceeded: None,
            }) => moment.moving.push((index, values, mean)),
            Some(Shape {
                values,
                exceeded: Some(exceeded),
            }) => held.push((index, values, mean, *exceeded)),
            None if line.duty.is_some() => {}
            None => {
                moment.floor += mean;
                moment.holding.push((index, mean));
            }
        }
    }
    // A line moves the level unless its level exceeded a thousandth of the time stays a hundredth
    // of the steady energy: then it holds its mean in it.
    let steady_energy = moment.floor + held.iter().map(|&(_, _, mean, _)| mean).sum::<f64>();
    for (index, values, mean, exceeded) in held {
        if mean * exceeded < HELD_SHARE * steady_energy {
            moment.floor += mean;
            moment.holding.push((index, mean));
        } else {
            moment.moving.push((index, values, mean));
        }
    }
    moment
}

impl Percentiles {
    /// The levels exceeded 5, 10, 50 and 90 % of each period's time.
    pub fn of(distributions: &[Distribution; PERIODS]) -> Self {
        let at = |exceeded: f64| std::array::from_fn(|p| distributions[p].exceeded_db(exceeded));
        Percentiles {
            l5: at(0.05),
            l10: at(0.1),
            l50: at(0.5),
            l90: at(0.9),
        }
    }
}

#[cfg(test)]
#[path = "percentiles_tests.rs"]
pub(crate) mod tests;
