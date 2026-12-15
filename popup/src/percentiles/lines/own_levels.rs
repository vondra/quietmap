//! A line alone over a steady floor: its levels and their shares, hour by hour and weather state
//! by weather state, and sums over them.

use super::*;

impl Line {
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
        self.own_terms(
            period,
            floor,
            |level_db, share| (level_db, share),
            |(level_db, share)| visit(level_db, share),
        );
    }

    /// Sums `term(level_db, share)` over every hour and weather state in `period`, as
    /// [`Line::own_levels`] visits them.
    pub(crate) fn own_period_sum(
        &self,
        period: usize,
        floor: f64,
        term: impl FnMut(f64, f64) -> f64,
    ) -> f64 {
        let mut sum = 0.0;
        self.own_terms(period, floor, term, |value| sum += value);
        sum
    }

    /// `term(level_db, share)` of each of the line's levels over a steady `floor` in `period`,
    /// handed to `consume` over every hour and weather state in state order: `term` runs once per
    /// distinct weather state, its values replayed for each state that shares it.
    fn own_terms<T: Copy>(
        &self,
        period: usize,
        floor: f64,
        mut term: impl FnMut(f64, f64) -> T,
        mut consume: impl FnMut(T),
    ) {
        if self.energy[period] <= 0.0 {
            if floor > 0.0 {
                consume(term(10.0 * floor.log10(), 1.0));
            }
            return;
        }
        let mut factors_buf = [1.0; 12];
        let n_factors = self.hour_factors(period, &mut factors_buf);
        let weight = 1.0 / (n_factors * WEATHER_STATES) as f64;
        let (unique_buf, n_unique, by_state) = self.unique_state_means(period);
        let unique = &unique_buf[..n_unique];
        let mut per_unique: [Vec<T>; WEATHER_STATES] = std::array::from_fn(|_| Vec::new());
        for &factor in &factors_buf[..n_factors] {
            for values in &mut per_unique[..n_unique] {
                values.clear();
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
                for &value in &per_unique[u] {
                    consume(value);
                }
            }
        }
    }
}
