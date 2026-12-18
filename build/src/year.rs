//! A year's calendar and public provenance; one admission rule for observations, derivations and practices.
#[path = "year_dates.rs"]
mod dates;
#[path = "year_inputs.rs"]
mod inputs;
#[path = "year_kind.rs"]
mod kind;
use chrono::{Datelike, Days};
use dates::{Interval, date};
pub use inputs::{PREPARATION_TABLE_KINDS, YearInputs};
pub use kind::{Admission, Kind};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub year: String,
    pub as_of: String,
    pub built: bool,
    pub flows: FlowWindow,
    pub inputs: Vec<Input>,
    pub unavailable: Vec<Unavailable>,
    #[serde(default)]
    pub validity: BTreeMap<String, Interval>,
    #[serde(default)]
    pub shared: BTreeSet<String>,
    #[serde(default)]
    pub rasters: Option<crate::rasters::config::RasterPlan>,
    #[serde(default)]
    pub railways: Option<crate::railways::config::RailPlan>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowWindow {
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub excluded_days: BTreeSet<String>,
    #[serde(default)]
    pub increment_days: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FallbackVintage {
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub id: String,
    pub kind: Kind,
    pub region: String,
    pub publisher: String,
    pub url: String,
    pub observed: Interval,
    pub published: Option<String>,
    pub licence: String,
    #[serde(rename = "public_ok")]
    pub _public_ok: bool,
    pub depends_on: Vec<String>,
    pub description: String,
    /// Publisher decoding parameters travel with the selected object, never with the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversion: Option<serde_json::Value>,
    /// An activity leaf of another year, earlier or later, declared to stand for the map's window:
    /// it is read over its own observed span.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_vintage: Option<FallbackVintage>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unavailable {
    pub id: String,
    pub kind: Kind,
    pub region: String,
    pub description: String,
    pub depends_on: Vec<String>,
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

impl Manifest {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let manifest: Self =
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        manifest
            .validate()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(railways) = &self.railways {
            railways.validate(self)?;
        }
        if let Some(rasters) = &self.rasters {
            rasters.validate(self)?;
        }
        if self.year.len() != 4 || !self.year.bytes().all(|b| b.is_ascii_digit()) {
            return Err("year must have four digits".into());
        }
        if self.built && self.inputs.is_empty() {
            return Err("a built year needs its input inventory".into());
        }
        let as_of = date(&self.as_of)?;
        let start = date(&self.flows.start)?;
        let end = date(&self.flows.end)?;
        if start >= end || end > as_of {
            return Err("flows must have start < end <= as_of (end exclusive)".into());
        }
        let regions: BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../years/regions.json"))
                .map_err(|e| e.to_string())?;
        let mut ids = BTreeSet::new();
        for (id, region, description) in self
            .inputs
            .iter()
            .map(|i| (&i.id, &i.region, &i.description))
            .chain(
                self.unavailable
                    .iter()
                    .map(|i| (&i.id, &i.region, &i.description)),
            )
        {
            if !identifier(id) || !ids.insert(id) {
                return Err(format!("invalid or repeated input id {id}"));
            }
            if region.is_empty() || description.trim().is_empty() {
                return Err(format!("{id}: region and description are required"));
            }
            let base = region.split(':').next().unwrap();
            if !regions.contains_key(base) {
                return Err(format!("{id}: unknown About region {region}"));
            }
        }
        for input in &self.inputs {
            let (_, observed_end) = input
                .observed
                .bounds()
                .map_err(|e| format!("{}: {e}", input.id))?;
            if let Some(published) = &input.published {
                dates::Interval {
                    start: published.clone(),
                    end: published.clone(),
                }
                .bounds()?;
            }
            if [&input.publisher, &input.url, &input.licence]
                .iter()
                .any(|v| v.trim().is_empty())
            {
                return Err(format!("{}: missing public source metadata", input.id));
            }
            if let Some(fallback) = &input.fallback_vintage {
                if input.kind.admission() != Admission::Activity {
                    return Err(format!(
                        "{}: fallback_vintage is only allowed on activity inputs",
                        input.id
                    ));
                }
                if !input.depends_on.is_empty() {
                    return Err(format!(
                        "{}: fallback_vintage is only allowed on leaf inputs",
                        input.id
                    ));
                }
                if self.validity.contains_key(&input.id) {
                    return Err(format!(
                        "{}: cannot combine validity and fallback_vintage",
                        input.id
                    ));
                }
                // Of another year: earlier (a timetable whose service ended before the window) or later.
                if (start..as_of).contains(&observed_end) {
                    return Err(format!(
                        "{}: fallback_vintage is only for observations ending before {start} or on or after {as_of}",
                        input.id
                    ));
                }
                if fallback.reason.trim().is_empty() {
                    return Err(format!("{}: fallback_vintage needs a reason", input.id));
                }
            }
        }
        for (id, interval) in &self.validity {
            let Some(input) = self.inputs.iter().find(|i| &i.id == id) else {
                return Err(format!("validity: unknown input {id}"));
            };
            if !input.kind.allows_validity() {
                return Err(format!(
                    "validity: {id} ({}) cannot declare validity",
                    input.kind
                ));
            }
            interval.bounds()?;
        }
        if self.shared.iter().any(|id| !ids.contains(id)) {
            return Err("shared: unknown input id".into());
        }
        for (id, dependencies) in self
            .inputs
            .iter()
            .map(|i| (&i.id, &i.depends_on))
            .chain(self.unavailable.iter().map(|i| (&i.id, &i.depends_on)))
        {
            for dependency in dependencies {
                if !ids.contains(dependency) {
                    return Err(format!("{id}: unknown dependency {dependency}"));
                }
            }
            self.admitted(id)?;
        }
        let mut seen = BTreeSet::new();
        for day in self
            .flows
            .excluded_days
            .iter()
            .chain(self.flows.increment_days.iter())
        {
            if !(start..end).contains(&date(day)?) || !seen.insert(day) {
                return Err(format!(
                    "flow sample {day}: repeated, excluded or outside window"
                ));
            }
        }
        if self.window().baseline_days.is_empty() {
            return Err("flow window has no admitted day".into());
        }
        Ok(())
    }

    /// Observed endpoints are inclusive; the map's state is the instant before as_of.
    /// A derivation is admitted only through every dependency, and validity covers that instant.
    pub fn admitted(&self, id: &str) -> Result<bool, String> {
        fn visit(
            manifest: &Manifest,
            id: &str,
            visiting: &mut BTreeSet<String>,
        ) -> Result<bool, String> {
            if !visiting.insert(id.into()) {
                return Err(format!("dependency cycle at {id}"));
            }
            let (dependencies, own) =
                if let Some(input) = manifest.inputs.iter().find(|i| i.id == id) {
                    let cutoff = date(&manifest.as_of)?;
                    let own = if let Some(validity) = manifest.validity.get(id) {
                        let (start, end) = validity.bounds()?;
                        start < cutoff
                            && end >= cutoff.pred_opt().ok_or("as-of has no preceding day")?
                    } else {
                        match input.kind.admission() {
                            Admission::Snapshot => input.observed.bounds()?.1 < cutoff,
                            Admission::Structure => true,
                            Admission::Activity => {
                                !input.depends_on.is_empty()
                                    || input.observed.bounds()?.1 < cutoff
                                    || input.fallback_vintage.is_some()
                            }
                        }
                    };
                    (&input.depends_on, own)
                } else if let Some(input) = manifest.unavailable.iter().find(|i| i.id == id) {
                    (&input.depends_on, false)
                } else {
                    return Err(format!("unknown dependency {id}"));
                };
            let mut admitted = own;
            for dependency in dependencies {
                admitted &= visit(manifest, dependency, visiting)?;
            }
            visiting.remove(id);
            Ok(admitted)
        }
        visit(self, id, &mut BTreeSet::new())
    }

    /// Solar geometry is an analytic annual cycle, not an observation of future traffic.
    pub fn solar_days(&self) -> Result<Vec<i64>, String> {
        let last = date(&self.as_of)?
            .pred_opt()
            .ok_or("as-of has no preceding day")?;
        let mut day =
            chrono::NaiveDate::from_ymd_opt(last.year(), 1, 1).ok_or("invalid calendar year")?;
        let mut days = Vec::new();
        while day.year() == last.year() {
            days.push(day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp());
            day = day
                .checked_add_days(Days::new(5))
                .ok_or("calendar overflow")?;
        }
        Ok(days)
    }
}

/// The roles of a day in an aircraft sampling window: its primary flights count (a baseline day),
/// its flights only the secondary provider saw count (an increment day).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayRoles {
    pub baseline: bool,
    pub increment: bool,
}

impl DayRoles {
    /// `(primary, secondary)` weights of a segment on such a day, given the window's `(baseline,
    /// increment)` counts: one average day of the window's baseline and increment days (the P/B +
    /// S/I estimator).
    pub fn weights(self, (baseline, increment): (usize, usize)) -> (f64, f64) {
        let share = |active: bool, count: usize| {
            if active {
                1.0 / count.max(1) as f64
            } else {
                0.0
            }
        };
        (
            share(self.baseline, baseline),
            share(self.increment, increment),
        )
    }

    pub fn counts_secondary_only(self, secondary_only: bool) -> bool {
        if secondary_only {
            self.increment
        } else {
            self.baseline
        }
    }
}

/// The sampling window of an aircraft/airport year: baseline days for primary flights and
/// increment days for flights only the secondary provider saw.
#[derive(Debug, Clone, Default)]
pub struct SamplingWindow {
    pub baseline_days: Vec<String>,
    pub increment_days: Vec<String>,
}

impl SamplingWindow {
    /// Sorted unique days of the window, each paired with its baseline/increment roles.
    pub fn days(&self) -> Vec<(String, DayRoles)> {
        let mut days: Vec<(String, DayRoles)> = self
            .baseline_days
            .iter()
            .chain(&self.increment_days)
            .map(|day| {
                (
                    day.clone(),
                    DayRoles {
                        baseline: self.baseline_days.contains(day),
                        increment: self.increment_days.contains(day),
                    },
                )
            })
            .collect();
        days.sort_by(|a, b| a.0.cmp(&b.0));
        days.dedup();
        days
    }

    /// `(primary, secondary)` weights of `day` in this window.
    pub fn day_weights(&self, day: &str) -> (f64, f64) {
        DayRoles {
            baseline: self.baseline_days.iter().any(|listed| listed == day),
            increment: self.increment_days.iter().any(|listed| listed == day),
        }
        .weights((self.baseline_days.len(), self.increment_days.len()))
    }
}

impl Manifest {
    pub fn window(&self) -> SamplingWindow {
        let mut day = date(&self.flows.start).expect("validated flow start");
        let end = date(&self.flows.end).expect("validated flow end");
        let mut baseline_days = Vec::new();
        while day < end {
            if !self.flows.excluded_days.contains(&day.to_string()) {
                baseline_days.push(day.to_string());
            }
            day = day.succ_opt().expect("validated flow end");
        }
        SamplingWindow {
            baseline_days,
            increment_days: self.flows.increment_days.clone(),
        }
    }
}

#[cfg(test)]
#[path = "year_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "year_storage_tests.rs"]
mod storage_tests;
