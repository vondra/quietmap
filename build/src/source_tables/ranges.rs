//! The year's weapon classes and published military range records, checked before anything
//! emits, and the typical range a field without a count is measured by: the median count and the
//! median area of the small-arms records that tell their shots and bring their outlines.

use super::table::read_rows;
use crate::sources::cells::{Z30Ring, ring_area_m2};
use crate::year::{Kind, YearInputs};
use physics::bands::{BANDS, PERIODS};
use physics::emission::shooting::{CIVILIAN_CLASSES, SMALL_ARMS_CLASS, WeaponClass};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WeaponRow {
    class: String,
    /// The table's weapon the class stands for, for the reader of the table.
    #[serde(rename = "weapon")]
    _weapon: String,
    single_shot_dba: f64,
    spectrum_db: [f64; BANDS],
}

/// One published range: where it is, what is fired there and what its publisher tells of it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RangeRecord {
    /// The range's name, its identity among the records.
    pub name: String,
    #[serde(rename = "country")]
    _country: String,
    /// A point ([longitude, latitude]) inside the mapped range the record is of.
    #[serde(default)]
    pub place: Option<[f64; 2]>,
    /// The range's own published outlines (rings of [longitude, latitude]) where the record
    /// brings them: the mapped ranges inside are parts of it.
    #[serde(default)]
    pub outlines: Vec<Vec<[f64; 2]>>,
    /// The weapon classes fired there, the first the one its shots a year are of.
    pub weapons: Vec<String>,
    #[serde(default)]
    pub shots_per_year: Option<f64>,
    /// Where the shots a year come from, in the few words the popup shows.
    #[serde(default)]
    pub shots_from: Option<String>,
    #[serde(default)]
    pub firing_days: Option<u16>,
    /// The shares of the published firing hours by day, in the evening and at night.
    #[serde(default)]
    pub period_shares: Option<[f64; PERIODS]>,
    pub publisher: String,
    pub url: String,
    #[serde(rename = "licence")]
    _licence: String,
    /// What the publisher gives, in words, for the reader of the table.
    #[serde(rename = "published")]
    _published: String,
}

impl RangeRecord {
    /// An outline as the builder's ring.
    pub fn ring(outline: &[[f64; 2]]) -> Z30Ring {
        outline
            .iter()
            .map(|&[longitude, latitude]| crate::dev4::degrees_to_z30(latitude, longitude))
            .collect()
    }

    /// Whether a ring crosses itself: no outline of a field does.
    fn crosses_itself(outline: &[[f64; 2]]) -> bool {
        let side = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let count = outline.len();
        let edge = |at: usize| (outline[at], outline[(at + 1) % count]);
        (0..count).any(|first| {
            // Edges that share an end touch there and do not cross.
            (first + 2..count)
                .filter(|&second| (second + 1) % count != first)
                .any(|second| {
                    let ((a, b), (c, d)) = (edge(first), edge(second));
                    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
                })
        })
    }

    fn check(&self, classes: &BTreeMap<String, WeaponClass>) -> Result<(), &'static str> {
        if self.place.is_some() != self.outlines.is_empty() {
            return Err("give a place or outlines, one of them");
        }
        let on_the_map = |&[longitude, latitude]: &[f64; 2]| {
            (-180.0..=180.0).contains(&longitude) && (-85.0..=85.0).contains(&latitude)
        };
        if !(self.place.iter().chain(self.outlines.iter().flatten())).all(on_the_map) {
            return Err("a point off the map");
        }
        for outline in &self.outlines {
            let distinct: BTreeSet<[u64; 2]> =
                (outline.iter().map(|point| point.map(f64::to_bits))).collect();
            if distinct.len() < 3 || distinct.len() != outline.len() {
                return Err("an outline under three points or with a point twice");
            }
            if Self::crosses_itself(outline) {
                return Err("an outline that crosses itself");
            }
        }
        if self.weapons.is_empty() || self.weapons.iter().any(|w| !classes.contains_key(w)) {
            return Err("names no weapon class of the year's table");
        }
        if self.shots_per_year.is_some() != self.shots_from.is_some() {
            return Err("a count says where it comes from, and only a count does");
        }
        if (self.shots_per_year).is_some_and(|shots| !shots.is_finite() || shots <= 0.0) {
            return Err("its shots a year are not a positive number");
        }
        // The typical range's shots are small arms': they cannot stand for another class.
        if self.shots_per_year.is_none() && self.weapons[0] != SMALL_ARMS_CLASS {
            return Err("without a count its first class must be the small arms'");
        }
        if self
            .firing_days
            .is_some_and(|days| !(1..=366).contains(&days))
        {
            return Err("its firing days are not days of a year");
        }
        if self.period_shares.is_some_and(|shares| {
            shares.iter().any(|share| !(0.0..=1.0).contains(share))
                || (shares.iter().sum::<f64>() - 1.0).abs() > 0.001
        }) {
            return Err("its period shares are not shares of one");
        }
        Ok(())
    }
}

/// The middle of positive `values`, between two middle ones their geometric mean (counts and
/// areas compare as levels do); `None` of none.
fn geometric_median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    match values.len() {
        0 => None,
        count if count % 2 == 1 => Some(values[count / 2]),
        count => Some((values[count / 2 - 1] * values[count / 2]).sqrt()),
    }
}

pub struct Ranges {
    pub weapons: BTreeMap<String, WeaponClass>,
    pub records: Vec<RangeRecord>,
    /// The typical range: the shots a year and the area a field without a count is measured by.
    pub typical_shots_per_year: f64,
    pub typical_area_m2: f64,
}

impl Ranges {
    pub fn read(inputs: &YearInputs) -> Result<Self, String> {
        let weapons = read_rows::<WeaponRow>(inputs, Kind::WeaponClasses)?;
        let records = read_rows::<RangeRecord>(inputs, Kind::MilitaryRanges)?;
        Self::of(
            weapons.into_iter().map(|row| {
                let class = WeaponClass {
                    single_shot_dba: row.single_shot_dba,
                    spectrum_db: row.spectrum_db,
                };
                (row.class, class)
            }),
            records,
        )
    }

    pub fn of(
        weapons: impl Iterator<Item = (String, WeaponClass)>,
        records: Vec<RangeRecord>,
    ) -> Result<Self, String> {
        let mut classes = BTreeMap::new();
        for (name, class) in weapons {
            let finite = class.single_shot_dba.is_finite()
                && class.spectrum_db.iter().all(|level| level.is_finite());
            if !finite || classes.insert(name.clone(), class).is_some() {
                return Err(format!("weapon-classes: {name}: repeated or not finite"));
            }
        }
        if let Some(missing) = CIVILIAN_CLASSES.iter().find(|c| !classes.contains_key(**c)) {
            return Err(format!("weapon-classes: no class {missing}"));
        }
        let mut names = BTreeSet::new();
        for record in &records {
            let error = |what: &str| format!("military-ranges: {}: {what}", record.name);
            record.check(&classes).map_err(error)?;
            if !names.insert(&record.name) {
                return Err(error("named twice"));
            }
        }
        // The small-arms fields whose count and whose own area are both told.
        let counted = || {
            (records.iter())
                .filter(|r| r.weapons[0] == SMALL_ARMS_CLASS && !r.outlines.is_empty())
                .filter_map(|record| Some((record, record.shots_per_year?)))
        };
        let areas = counted().map(|(record, _)| {
            (record.outlines.iter())
                .filter_map(|outline| ring_area_m2(&RangeRecord::ring(outline)))
                .sum()
        });
        let (Some(typical_shots_per_year), Some(typical_area_m2)) = (
            geometric_median(counted().map(|(_, shots)| shots).collect()),
            geometric_median(areas.collect()),
        ) else {
            return Err(
                "military-ranges: no small-arms record tells its shots a year and its outline"
                    .into(),
            );
        };
        Ok(Ranges {
            weapons: classes,
            records,
            typical_shots_per_year,
            typical_area_m2,
        })
    }
}

#[cfg(test)]
#[path = "ranges_tests.rs"]
mod tests;
