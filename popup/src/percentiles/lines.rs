//! Source groups as fluctuating lines and their shapes over time.

use super::*;

/// One source whose level varies in time: its mean energy, its means in the weather states and
/// lambda per period (infinite for a steady source, whose level follows the weather alone).
#[derive(Clone)]
pub struct Line {
    /// The contributor's group: the lines are added in its order, so a click repeats exactly.
    pub(crate) key: u64,
    pub energy: [f64; PERIODS],
    /// Per period its mean in each of the [`WEATHER_STATES`] ([`Line::state_means`]).
    pub(super) means: [[f64; WEATHER_STATES]; PERIODS],
    pub(super) lambda: [f64; PERIODS],
    /// A road's hourly profile ([`hour_factor`]); `None` keeps the period's mean every hour.
    pub(super) profile: Option<usize>,
    /// An event source's share of each period it sounds: on, it is its mean over the duty; off,
    /// silent.
    pub(super) duty: Option<[f64; PERIODS]>,
    /// A stream of passes of one level (the flights of one class, `crate::aircraft::FlightPasses`):
    /// the passes in progress per period on average, their number at a moment Poisson, each at
    /// the line's mean over that average.
    pub(super) passing: Option<[f64; PERIODS]>,
}

/// A source group heard at a place, what its line is made of: its group, layer, energy per period
/// and weather, its nearest piece's emitters' distance from the receiver and where its display
/// fields are read (a click's contributor, or a painted pixel's exactly evaluated sources of one
/// group).
#[derive(Clone, Copy)]
pub struct Group<'a> {
    pub key: u64,
    pub layer: Layer,
    pub energy: [f64; PERIODS],
    pub weather: &'a Weather,
    pub slant_distance_m: f64,
    pub display: DisplayRef,
}

impl crate::update::Contributor {
    pub fn group(&self) -> Group<'_> {
        Group {
            key: self.group_key,
            layer: self.layer,
            energy: self.energy,
            weather: &self.weather,
            slant_distance_m: self.slant_distance_m,
            display: self.display,
        }
    }
}

/// What a line is made of, period by period: its energy, its mean in each
/// weather state and its lambda; its hourly profile, an event's duty and a stream of passes'
/// mean number in progress.
pub struct LineParts {
    pub energy: [f64; PERIODS],
    pub means: [[f64; WEATHER_STATES]; PERIODS],
    pub lambda: [f64; PERIODS],
    pub profile: Option<usize>,
    pub duty: Option<[f64; PERIODS]>,
    pub passing: Option<[f64; PERIODS]>,
}

impl Line {
    /// Its parts in the same weather states as the click (a port of the distributions reads them).
    pub fn parts(&self) -> LineParts {
        LineParts {
            energy: self.energy,
            means: self.means,
            lambda: self.lambda,
            profile: self.profile,
            duty: self.duty,
            passing: self.passing,
        }
    }

    /// A steady line holding its weather-state `means` (optionally following hourly `profile`),
    /// used when map-resolution folding collapses minor fluctuating lines into steady energy.
    pub fn steady(means: [[f64; WEATHER_STATES]; PERIODS], profile: Option<usize>) -> Self {
        let energy = means.map(|period| {
            if period.iter().any(|&value| value > 0.0) {
                1.0
            } else {
                0.0
            }
        });
        Line {
            key: u64::MAX,
            energy,
            means,
            lambda: [f64::INFINITY; PERIODS],
            profile,
            duty: None,
            passing: None,
        }
    }

    /// A group's line by its `passes`: steady but for its events, or its passes; none where its
    /// traffic is unknown.
    pub fn of(group: &Group, passes: &Passes) -> Option<Self> {
        let Group {
            key,
            energy,
            weather,
            slant_distance_m,
            ..
        } = *group;
        let (lambda, profile, duty) = match *passes {
            Passes::Steady(duty) => ([f64::INFINITY; PERIODS], None, duty),
            _ => {
                let (per_hour, speed, profile) = passes.traffic(energy)?;
                (lambda(per_hour, speed, slant_distance_m), profile, None)
            }
        };
        Some(Line {
            key,
            energy,
            means: weather_means(weather, energy),
            lambda,
            profile,
            duty,
            passing: None,
        })
    }

    /// The flights heard, a line a class of their passes that sounds
    /// (`crate::aircraft::FlightPasses`), in the classes' order; flights sound alike in every
    /// weather state.
    pub fn flight_passes(passes: &crate::aircraft::FlightPasses) -> Vec<Self> {
        (0..crate::aircraft::PASS_CLASSES)
            .filter(|&class| (0..PERIODS).any(|p| passes.energy[p][class] > 0.0))
            .map(|class| {
                let energy: [f64; PERIODS] = std::array::from_fn(|p| passes.energy[p][class]);
                Line {
                    key: u64::MAX,
                    energy,
                    means: energy.map(|mean| [mean; WEATHER_STATES]),
                    lambda: [f64::INFINITY; PERIODS],
                    profile: None,
                    duty: None,
                    passing: Some(std::array::from_fn(|p| passes.passing[p][class])),
                }
            })
            .collect()
    }

    /// A line of passes at `lambda` with `weather`'s means: the distributions' tests'.
    #[cfg(test)]
    pub(crate) fn at_lambda(
        weather: &Weather,
        (energy, lambda): ([f64; PERIODS], [f64; PERIODS]),
    ) -> Self {
        Line {
            key: u64::MAX,
            energy,
            means: weather_means(weather, energy),
            lambda,
            profile: None,
            duty: None,
            passing: None,
        }
    }

    /// The line's mean in each weather state of `period`.
    pub(crate) fn state_means(&self, period: usize) -> [f64; WEATHER_STATES] {
        self.means[period]
    }

    /// Classifies how the line varies around its mean in hours of `period` with flow `factor`,
    /// shared between [`Self::shape`] and [`Self::own_levels`].
    fn kind(&self, period: usize, factor: f64) -> LineKind {
        if let Some(passing) = self.passing {
            // A class moves the level whenever it sounds, as an event does: held at its mean
            // beside a louder class, a quieter one would hum on between both classes' passes.
            // (A share of the time under the least normal number holds its mean too: no f64
            // holds its intensity while passing.)
            let mean = passing[period];
            return if (f64::MIN_POSITIVE..PASSES_HOLD_MEAN).contains(&mean) {
                LineKind::Passes(mean)
            } else {
                LineKind::Steady
            };
        }
        let lambda = self.lambda[period] * factor;
        match self.duty.map(|duty| duty[period]) {
            Some(duty) if duty > 0.0 => LineKind::Duty(duty),
            Some(_) => LineKind::Silent,
            None if lambda <= 0.0 || lambda >= HOLDS_MEAN_LAMBDA => LineKind::Steady,
            None => LineKind::Kurze(lambda),
        }
    }

    /// The line's shape in hours of `period` with `factor` its flow then against the period's
    /// mean; `None` where it holds its mean (a dense or zero-rate line) or is silent (an event off
    /// then).
    pub(crate) fn shape(&self, period: usize, factor: f64) -> Option<Shape> {
        match self.kind(period, factor) {
            LineKind::Steady | LineKind::Silent => None,
            LineKind::Passes(mean) => Some(Shape {
                values: pass_values(mean),
                exceeded: None,
            }),
            LineKind::Duty(duty) => Some(Shape {
                values: line_values(0.0, Some(duty)),
                exceeded: None,
            }),
            LineKind::Kurze(lambda) => Some(Shape {
                values: line_values(lambda, None),
                exceeded: Some(relative_intensity(lambda, 1.0 - HELD_EXCEEDED)),
            }),
        }
    }

    fn hour_factors(&self, period: usize, buf: &mut [f64; 12]) -> usize {
        match self.profile {
            Some(profile) => {
                let hours = PERIOD_HOURS[period] as usize;
                for (slot, dst) in buf[..hours].iter_mut().enumerate() {
                    *dst = hour_factor(profile, period, slot);
                }
                hours
            }
            None => {
                buf[0] = 1.0;
                1
            }
        }
    }

    fn unique_state_means(
        &self,
        period: usize,
    ) -> ([f64; WEATHER_STATES], usize, [usize; WEATHER_STATES]) {
        let mut unique = [0.0; WEATHER_STATES];
        let mut n_unique = 0usize;
        let mut by_state = [0usize; WEATHER_STATES];
        for (state, mean) in self.state_means(period).into_iter().enumerate() {
            if let Some(idx) = unique[..n_unique].iter().position(|&m| m == mean) {
                by_state[state] = idx;
            } else {
                by_state[state] = n_unique;
                unique[n_unique] = mean;
                n_unique += 1;
            }
        }
        (unique, n_unique, by_state)
    }

    fn visit_factor_unique(
        kind: LineKind,
        floor: f64,
        factor: f64,
        weight: f64,
        unique_means: &[f64],
        mut push: impl FnMut(usize, f64, f64),
    ) {
        let mut visit_pairs = |values: &[(f64, f64)]| {
            let silent = 1.0 - values.iter().map(|(_, share)| share).sum::<f64>();
            for (u, &mean) in unique_means.iter().enumerate() {
                for &(relative, share) in values.iter().chain([(0.0, silent)].iter()) {
                    let total = floor + mean * factor * relative;
                    if total > 0.0 && share > 0.0 {
                        push(u, 10.0 * total.log10(), share * weight);
                    }
                }
            }
        };
        match kind {
            LineKind::Steady => visit_pairs(&[(1.0, 1.0)]),
            LineKind::Silent => visit_pairs(&[]),
            LineKind::Duty(duty) => visit_pairs(&[(0.0, 1.0 - duty), (1.0 / duty, duty)]),
            LineKind::Passes(mean) => visit_pairs(pass_values(mean).pairs()),
            LineKind::Kurze(lambda) if floor == 0.0 => {
                let mut base_dbs = [(0usize, 0.0f64); WEATHER_STATES];
                let mut count = 0usize;
                for (u, &mean) in unique_means.iter().enumerate() {
                    let m = mean * factor;
                    if m > 0.0 {
                        base_dbs[count] = (u, 10.0 * m.log10());
                        count += 1;
                    }
                }
                if count > 0 {
                    let active = &base_dbs[..count];
                    crate::distribution::visit_kurze_levels_db(lambda, |rel_db, share| {
                        if rel_db.is_finite() && share > 0.0 {
                            let share_w = share * weight;
                            for &(u, base_db) in active {
                                push(u, base_db + rel_db, share_w);
                            }
                        }
                    });
                }
            }
            LineKind::Kurze(lambda) => {
                crate::distribution::visit_kurze_values(lambda, |relative, share| {
                    if share > 0.0 {
                        let share_w = share * weight;
                        for (u, &mean) in unique_means.iter().enumerate() {
                            let total = floor + mean * factor * relative;
                            if total > 0.0 {
                                push(u, 10.0 * total.log10(), share_w);
                            }
                        }
                    }
                });
            }
        }
    }

    /// The line alone over a steady `floor` in `period`: each of its levels (dB) with its share of
    /// the period, over every hour and weather state in state order; silence apart.
    pub fn own_levels(&self, period: usize, floor: f64, visit: &mut dyn FnMut(f64, f64)) {
        if self.energy[period] <= 0.0 {
            if floor > 0.0 {
                visit(10.0 * floor.log10(), 1.0);
            }
            return;
        }
        let mut factors_buf = [1.0; 12];
        let n_factors = self.hour_factors(period, &mut factors_buf);
        let weight = 1.0 / (n_factors * WEATHER_STATES) as f64;
        let (unique_buf, n_unique, by_state) = self.unique_state_means(period);
        let unique = &unique_buf[..n_unique];
        let mut per_unique: [Vec<(f64, f64)>; WEATHER_STATES] = std::array::from_fn(|_| Vec::new());
        for &factor in &factors_buf[..n_factors] {
            for v in &mut per_unique[..n_unique] {
                v.clear();
            }
            Self::visit_factor_unique(
                self.kind(period, factor),
                floor,
                factor,
                weight,
                unique,
                |u, level_db, share_w| per_unique[u].push((level_db, share_w)),
            );
            for &u in &by_state {
                for &(level_db, share_w) in &per_unique[u] {
                    visit(level_db, share_w);
                }
            }
        }
    }

    /// Sums `term(level_db, share)` over every hour and weather state in `period`, evaluating
    /// `term` once per unique weather state and replaying the per-state terms in state order.
    pub(crate) fn own_period_sum(
        &self,
        period: usize,
        floor: f64,
        mut term: impl FnMut(f64, f64) -> f64,
    ) -> f64 {
        if self.energy[period] <= 0.0 {
            return if floor > 0.0 {
                term(10.0 * floor.log10(), 1.0)
            } else {
                0.0
            };
        }
        let mut factors_buf = [1.0; 12];
        let n_factors = self.hour_factors(period, &mut factors_buf);
        let weight = 1.0 / (n_factors * WEATHER_STATES) as f64;
        let (unique_buf, n_unique, by_state) = self.unique_state_means(period);
        let unique = &unique_buf[..n_unique];
        let mut per_unique: [Vec<f64>; WEATHER_STATES] = std::array::from_fn(|_| Vec::new());
        let mut sum = 0.0;
        for &factor in &factors_buf[..n_factors] {
            for v in &mut per_unique[..n_unique] {
                v.clear();
            }
            Self::visit_factor_unique(
                self.kind(period, factor),
                floor,
                factor,
                weight,
                unique,
                |u, level_db, share_w| per_unique[u].push(term(level_db, share_w)),
            );
            for &u in &by_state {
                for &val in &per_unique[u] {
                    sum += val;
                }
            }
        }
        sum
    }
}

/// How a line's instantaneous level varies around its mean in one hour.
enum LineKind {
    Steady,
    Silent,
    Kurze(f64),
    Duty(f64),
    Passes(f64),
}

/// A line at least this dense (Kurze's lambda) holds its mean: its level stays within about 0.5 dB.
pub const HOLDS_MEAN_LAMBDA: f64 = 10.0;
/// A stream of passes with at least this many in progress on average holds its mean: their number
/// then varies as little as that line's intensity (1 / sqrt(2 pi lambda) of the mean).
pub const PASSES_HOLD_MEAN: f64 = 2.0 * std::f64::consts::PI * HOLDS_MEAN_LAMBDA;
/// A line held at its mean: one whose level exceeded a thousandth of the time stays a hundredth of
/// the steady energy's (20 dB under it), so it moves no level by more than a bin but for moments
/// too rare to count.
pub const HELD_EXCEEDED: f64 = 1e-3;
pub const HELD_SHARE: f64 = 1e-2;

/// Every line at its period's mean flow every hour.
pub(crate) fn at_mean_flow(lines: &mut [Line]) {
    for line in lines {
        line.profile = None;
    }
}

/// The lines of `groups` summing to `total` per period: every one with traffic in its fields (or
/// steady but for its events) over `share_min` of its period, in a fixed order; and what is left
/// of each period's energy, steady.
fn lines<'a>(
    groups: impl Iterator<Item = Group<'a>>,
    total: [f64; PERIODS],
    share_min: f64,
    passes: &dyn Fn(&Group) -> Result<Passes, String>,
) -> Result<(Vec<Line>, [f64; PERIODS]), String> {
    let mut lines = groups
        .filter(|group| (0..PERIODS).any(|p| group.energy[p] > share_min * total[p]))
        .filter_map(|group| (passes(&group).map(|passes| Line::of(&group, &passes))).transpose())
        .collect::<Result<Vec<Line>, String>>()?;
    // The contributors come from hash maps: a fixed order keeps a click's rounding the same.
    lines.sort_by_key(|line| line.key);
    let steady = std::array::from_fn(|p| {
        (total[p] - lines.iter().map(|line| line.energy[p]).sum::<f64>()).max(0.0)
    });
    Ok((lines, steady))
}

/// The lines of a click, every contributor of `selections` and the `flights` heard
/// ([`Line::flight_passes`]), and what is left of each period's energy, steady.
pub fn click_lines(
    selections: &[LayerSelection],
    flights: &[Line],
    passes: &dyn Fn(&Group) -> Result<Passes, String>,
) -> Result<(Vec<Line>, [f64; PERIODS]), String> {
    let total: [f64; PERIODS] =
        std::array::from_fn(|p| selections.iter().map(|s| s.answer_energy()[p]).sum::<f64>());
    let groups = (selections.iter())
        .flat_map(|selection| selection.contributors.values())
        .map(|contributor| contributor.group());
    place_lines(groups, total, flights, passes)
}

/// The lines of a place heard with `total` energy per period: its `groups` that move the level and
/// the `flights` heard (the lines of [`Line::flight_passes`]), and what is left of each period's
/// energy, steady.
pub fn place_lines<'a>(
    groups: impl Iterator<Item = Group<'a>>,
    total: [f64; PERIODS],
    flights: &[Line],
    passes: &dyn Fn(&Group) -> Result<Passes, String>,
) -> Result<(Vec<Line>, [f64; PERIODS]), String> {
    let (mut lines, mut steady) = lines(groups, total, FLUCTUATING_SHARE_MIN, passes)?;
    for flight_line in flights {
        for (steady, energy) in steady.iter_mut().zip(flight_line.energy) {
            *steady = (*steady - energy).max(0.0);
        }
    }
    lines.extend_from_slice(flights);
    Ok((lines, steady))
}

/// Contributors under this share of their period's energy count as steady (their fluctuation does
/// not move a percentile of the sum).
pub const FLUCTUATING_SHARE_MIN: f64 = 1e-4;
