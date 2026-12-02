//! Manifest-bound classification rules, publisher recipes and geographic coverage are data.

use super::records::{Facility, INDUSTRY};
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub countries: Vec<u16>,
    pub bbox: [f64; 4],
    #[serde(default)]
    pub exclude: Vec<[f64; 4]>,
    #[serde(default)]
    pub include: Vec<[f64; 4]>,
    #[serde(default)]
    pub source_land: bool,
    #[serde(default)]
    pub bbox_ownership: bool,
}

impl Scope {
    pub fn area_contains(&self, latitude: f64, longitude: f64, country: u16) -> bool {
        let inside = |b: &[f64; 4]| {
            latitude >= b[0] && longitude >= b[1] && latitude <= b[2] && longitude <= b[3]
        };
        if self.source_land {
            return self.owns(latitude, longitude, country);
        }
        inside(&self.bbox)
            && !self.exclude.iter().any(inside)
            && (self.include.is_empty() || self.include.iter().any(inside))
    }
    pub fn owns(&self, latitude: f64, longitude: f64, country: u16) -> bool {
        if self.bbox_ownership {
            latitude >= self.bbox[0]
                && longitude >= self.bbox[1]
                && latitude <= self.bbox[2]
                && longitude <= self.bbox[3]
        } else {
            self.countries.contains(&country)
        }
    }
    pub fn mapped(&self, row: &Facility) -> bool {
        self.owns(row.latitude, row.longitude, row.country)
            && self.area_contains(row.latitude, row.longitude, row.country)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusRule {
    pub fields: Vec<String>,
    pub pattern: String,
    #[serde(default)]
    pub operating_pattern: String,
    #[serde(default)]
    pub inactive_pattern: String,
    #[serde(default)]
    pub blank: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputSpec {
    pub input: String,
    pub format: String,
    pub classifier: String,
    pub source_id: u16,
    pub authority_rank: u8,
    pub authority_edition: u16,
    #[serde(default)]
    pub activity: u16,
    pub scope: Option<Scope>,
    pub status: Option<StatusRule>,
    #[serde(default)]
    pub identities: Vec<String>,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub capacity_fields: Vec<String>,
    #[serde(default)]
    pub capacity_unit: String,
    #[serde(default = "one")]
    pub capacity_scale: f64,
    #[serde(default)]
    pub start_fields: Vec<String>,
    #[serde(default)]
    pub end_fields: Vec<String>,
    #[serde(default)]
    pub geometry_types: Vec<String>,
    pub deduplicate_digits: Option<usize>,
    #[serde(default)]
    pub deduplicate_group: String,
    #[serde(default)]
    pub containment: bool,
    #[serde(default)]
    pub point_land: bool,
    #[serde(default)]
    pub known_empty: bool,
    pub border_names: Option<String>,
    pub minimum_voltage: Option<f64>,
    #[serde(default)]
    pub voltage_positive_only: bool,
    #[serde(default)]
    pub voltage_fields: Vec<String>,
}
fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameRule {
    pub keywords: Vec<String>,
    pub activity: u16,
    pub source_id: u16,
    pub authority_rank: u8,
    pub authority_edition: u16,
    pub bbox: Option<[f64; 4]>,
    #[serde(default)]
    pub excluded_countries: Vec<u16>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub inputs: Vec<InputSpec>,
    pub names: Vec<NameRule>,
    pub activity_order: BTreeMap<u16, f64>,
    pub coal_sources: Vec<u16>,
    pub subtype_divisions: BTreeMap<u8, Vec<u16>>,
    pub source_divisions: BTreeMap<u8, Vec<u16>>,
    pub overlap_minimum_m2: f64,
    pub overlap_area_ratio: f64,
    pub estate_min_area_m2: f64,
    pub estate_unnamed_area_m2: f64,
    pub estate_cluster_min_points: usize,
    pub estate_keywords: Vec<String>,
}

/// Heavy 300 ha divisions (owned by `physics`) plus power (35) and sewage (37): one point must not
/// stamp these across a multi-tenant estate.
fn is_estate_blocked_activity(activity: u16) -> bool {
    let division = activity / 100;
    physics::emission::industrial::is_heavy_division(division) || matches!(division, 35 | 37)
}

fn has_explicit_power_tag(osm_tags: &str) -> bool {
    osm_tags.contains("\"power\":\"plant\"")
        || osm_tags.contains("\"power\":\"generator\"")
        || osm_tags.contains("\"plant:source\":")
        || osm_tags.contains("\"generator:source\":")
}

/// Effective site subtype: uses OSM's `site_subtype`, and recognizes `power=plant|generator` tags
/// on already-extracted OSM trees that predate `SUBTYPE_POWER`.
fn effective_subtype(site: &Facility) -> u8 {
    if site.site_subtype == physics::emission::industrial::SUBTYPE_POWER
        || (matches!(site.site_subtype, 0 | 2) && has_explicit_power_tag(&site.osm_tags))
    {
        physics::emission::industrial::SUBTYPE_POWER
    } else {
        site.site_subtype
    }
}

fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

/// A keyword of four letters or fewer, or a phrase of several words, must start a word: "huta"
/// never matches "Chutana" nor "port of" "Airport of", while "mine" still matches "Minera" and
/// "Mines". A longer single word also matches inside a compound ("kraftwerk" in "Heizkraftwerk"),
/// and CJK names have no word boundaries. A keyword's own spaces are part of it.
fn contains_phrase(haystack: &str, phrase: &str) -> bool {
    let word = phrase.trim();
    if word.is_empty() {
        return false;
    }
    let starts_a_word =
        !word.chars().any(is_cjk) && (word.chars().count() <= 4 || word.contains(' '));
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(phrase) {
        let at = start + offset;
        if !starts_a_word
            || haystack[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric())
        {
            return true;
        }
        start = at + haystack[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

impl Model {
    pub fn read(path: &Path) -> Result<Self> {
        let model: Self = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(
            model.overlap_minimum_m2 > 0.0 && model.overlap_area_ratio >= 1.0,
            "invalid facility overlap model"
        );
        ensure!(
            model.estate_min_area_m2 > 0.0
                && model.estate_unnamed_area_m2 >= model.estate_min_area_m2
                && model.estate_cluster_min_points >= 1,
            "invalid facility estate model"
        );
        let mut inputs = std::collections::BTreeSet::new();
        for spec in &model.inputs {
            ensure!(
                inputs.insert(&spec.input)
                    && spec.capacity_scale.is_finite()
                    && spec.capacity_scale > 0.0,
                "invalid or duplicate facility input"
            );
        }
        Ok(model)
    }
    pub fn accepts(&self, site: &Facility, activity: u16) -> bool {
        site.source_type < 10
            && [
                self.subtype_divisions.get(&effective_subtype(site)),
                self.source_divisions.get(&site.source_type),
            ]
            .into_iter()
            .flatten()
            .all(|divisions| divisions.contains(&(activity / 100)))
    }
    fn matches_name_division(&self, site: &Facility, predicate: impl Fn(u16) -> bool) -> bool {
        let lower = site.name.as_deref().unwrap_or("").trim().to_lowercase();
        if lower.is_empty() {
            return false;
        }
        self.names.iter().any(|rule| {
            rule.activity > 0
                && predicate(rule.activity / 100)
                && !rule.bbox.is_some_and(|b| {
                    site.latitude < b[0]
                        || site.longitude < b[1]
                        || site.latitude > b[2]
                        || site.longitude > b[3]
                })
                && !rule.excluded_countries.contains(&site.country)
                && rule.keywords.iter().any(|kw| contains_phrase(&lower, kw))
        })
    }
    pub fn is_multi_tenant_estate(&self, site: &Facility) -> bool {
        if site.source_type != 0 || effective_subtype(site) != 0 {
            return false;
        }
        let area = f64::from(site.area_m2.unwrap_or(0.0));
        let lower = site.name.as_deref().unwrap_or("").trim().to_lowercase();
        if lower.is_empty() {
            // An unnamed generic industrial zone over estate_unnamed_area_m2 with no operator tag
            // is treated as a multi-tenant zone rather than a single heavy plant.
            return area > self.estate_unnamed_area_m2 && !site.osm_tags.contains("\"operator\":");
        }
        area >= self.estate_min_area_m2
            && !self.matches_name_division(site, physics::emission::industrial::is_heavy_division)
            && self
                .estate_keywords
                .iter()
                .any(|kw| contains_phrase(&lower, kw))
    }
    /// Point-observation admission gate (never applied to national concession areas): enforces
    /// subtype/source rules, confines power points (including solar) to power sites or unnamed
    /// generic polygons, and blocks heavy/power/sewage spread over multi-tenant estates unless
    /// the sector is the estate's own: a cluster of its points that is also at least half of all
    /// the estate's register points (a dense register puts three foundries in any large zone).
    pub fn accepts_point(
        &self,
        site: &Facility,
        activity: u16,
        same_division_points: usize,
        all_points: usize,
    ) -> bool {
        if !self.accepts(site, activity) {
            return false;
        }
        let subtype = effective_subtype(site);
        if activity / 100 == 35 && subtype != physics::emission::industrial::SUBTYPE_POWER {
            if subtype != 0 || site.osm_tags.contains("\"telecom\":") {
                return false;
            }
            let has_name = site.name.as_deref().is_some_and(|s| !s.trim().is_empty());
            if has_name && !self.matches_name_division(site, |div| div == 35) {
                return false;
            }
        }
        if is_estate_blocked_activity(activity)
            && self.is_multi_tenant_estate(site)
            && (same_division_points < self.estate_cluster_min_points
                || 2 * same_division_points < all_points)
        {
            return false;
        }
        true
    }
    /// A solar register's units make an unnamed generic site a solar farm only when together they
    /// would cover half of it at the median density of mapped solar farms; a smaller array is a
    /// roof on a working warehouse or factory.
    pub fn is_rooftop_solar(&self, site: &Facility, solar_kw: f64) -> bool {
        let unnamed = site.name.as_deref().is_none_or(|s| s.trim().is_empty());
        let farm_mw = f64::from(site.area_m2.unwrap_or(0.0)) / 10_000.0
            * physics::emission::industrial::SOLAR_MW_PER_HA_UNTAGGED;
        unnamed && effective_subtype(site) == 0 && solar_kw / 1_000.0 < farm_mw / 2.0
    }
    /// Restricts extractive closures (mining, oil/gas wells, quarries) to mines/quarries and
    /// prevents a single retired tenant from silencing a multi-tenant estate. Power closures are
    /// already restricted to power sites or unnamed generic polygons by `accepts_point`.
    pub fn accepts_inactive(&self, site: &Facility, activity: u16) -> bool {
        if self.is_multi_tenant_estate(site) {
            return false;
        }
        if matches!(activity / 100, 5..=8) {
            return site.source_type == physics::emission::industrial::SOURCE_QUARRY
                || effective_subtype(site) == 3
                || self.matches_name_division(site, |div| matches!(div, 5..=8));
        }
        true
    }
    pub fn beats(&self, a: &Facility, b: &Facility) -> bool {
        let coal = |f: &Facility| self.coal_sources.contains(&f.source_id) && f.activity / 100 == 5;
        let mining = |f: &Facility| matches!(f.activity / 100, 7 | 8);
        if coal(a) && mining(b) {
            return true;
        }
        if coal(b) && mining(a) {
            return false;
        }
        let priority = |f: &Facility| (f.authority_rank, f.authority_edition, f.source_id);
        if priority(a) != priority(b) {
            return priority(a) > priority(b);
        }
        let loudness = |code: u16| {
            self.activity_order
                .get(&code)
                .or_else(|| self.activity_order.get(&(code / 100 * 100)))
                .copied()
                .unwrap_or(-1.0)
        };
        loudness(a.activity) > loudness(b.activity)
    }
}

impl Model {
    pub fn infer_names(&self, sites: &mut [Facility]) {
        for site in sites {
            if site.role != INDUSTRY || site.source_type >= 10 || site.classification == 1 {
                continue;
            }
            let lower = site.name.as_deref().unwrap_or("").to_lowercase();
            for rule in &self.names {
                if rule.bbox.is_some_and(|b| {
                    site.latitude < b[0]
                        || site.longitude < b[1]
                        || site.latitude > b[2]
                        || site.longitude > b[3]
                }) || rule.excluded_countries.contains(&site.country)
                {
                    continue;
                }
                if !rule
                    .keywords
                    .iter()
                    .any(|word| contains_phrase(&lower, word))
                {
                    continue;
                }
                if rule.activity > 0 && self.accepts(site, rule.activity) {
                    site.activity = rule.activity;
                    site.source_id = rule.source_id;
                    site.authority_rank = rule.authority_rank;
                    site.authority_edition = rule.authority_edition;
                    site.classification = 2;
                    site.source = "facility-model".into();
                }
                break;
            }
        }
    }
}
