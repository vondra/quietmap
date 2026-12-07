//! Military ranges and training areas in the industrial layer. A field is every part of one
//! mapped element, or a published record's own outlines, and is decided once for the whole world:
//! its area, whether it is a part of another field, its record and its shots a year. It then emits
//! them over its outlines, square by square. The shots are its record's where one tells them, else
//! a typical range's, fewer in proportion for a field smaller than the typical one
//! (`source_tables::Ranges`). A danger area is a line on a map (a border strip, a closed sea), not
//! a place where firing is known: it emits nothing.

use super::cells::{
    AUDIBILITY_FLOOR_DBA, PreparedRing, SitePoint, Z30Ring, lattice_cells_within, point_piece,
    push_site_points, ring_area_m2,
};
use super::industry::IndustrialRow;
use super::{Converted, displayed_duty, fields, group_key};
use crate::dev4::{Square, degrees_to_z30, z30_corner_degrees};
use crate::rings::across_antimeridian;
use crate::source_tables::{RangeRecord, Ranges};
use physics::bands::PERIOD_HOURS;
use physics::emission::industrial::SOURCE_MILITARY_RANGE;
use physics::emission::shooting::{BY_DAY, SMALL_ARMS_CLASS, shooting_sound_power};
use physics::emission::spectrum::SoundPower;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use tiles::sources::{Attribute, GROUND_FROM_TERRAIN, Layer};

/// The `osm_kind` of a row made of a record's own outline.
const RECORD_KIND: &str = "range-record";
/// A shot is fired from the shoulder or the ground, as on a civilian range.
const SHOT_HEIGHT_M: f64 = 1.5;
/// A part up to this area emits from one point, a larger one from cells (as industrial sites).
const SINGLE_POINT_UP_TO_M2: f64 = 5_000.0;
/// A larger part emits from cells of this side, as industrial sites do. A coarser lattice for a
/// large field was measured and not taken: it loses the shots near a receiver inside the field
/// (3 dB at cells of 220 to 350 m, 6 to 12 dB at 640 m to 1.6 km) and moves single points at its
/// fence by as much.
const CELL_M: f64 = 75.0;

/// One outline of a field: its ring less its holes.
struct Part {
    ring: Z30Ring,
    outline: PreparedRing,
    holes: Vec<PreparedRing>,
    centre: (i32, i32),
    area_m2: f64,
    /// Its points, sampled when a square first asks for them.
    points: OnceLock<Vec<SitePoint>>,
}

impl Part {
    fn of(row: &IndustrialRow) -> Option<Part> {
        let holes: Vec<&Z30Ring> = row.holes.iter().filter(|hole| hole.len() >= 3).collect();
        let hollow: f64 = holes.iter().filter_map(|hole| ring_area_m2(hole)).sum();
        Some(Part {
            outline: PreparedRing::new(&row.ring)?,
            holes: (holes.iter().filter_map(|hole| PreparedRing::new(hole))).collect(),
            centre: row.centroid,
            area_m2: (ring_area_m2(&row.ring)? - hollow).max(1.0),
            ring: row.ring.clone(),
            points: OnceLock::new(),
        })
    }

    /// Where the part emits from, each point with the area it stands for: its centre, or the
    /// cells of its lattice, their samples scaled to its area.
    fn points(&self) -> &[SitePoint] {
        self.points.get_or_init(|| {
            let mut cells = if self.area_m2 <= SINGLE_POINT_UP_TO_M2 {
                Vec::new()
            } else {
                lattice_cells_within(&self.ring, &self.holes, CELL_M)
            };
            let sampled_m2: f64 = cells.iter().map(|cell| cell.area_m2).sum();
            for cell in &mut cells {
                cell.area_m2 *= self.area_m2 / sampled_m2;
            }
            // A part too small or too thin for the lattice emits from its centre.
            if cells.is_empty() {
                let (lat, lon) = z30_corner_degrees(self.centre.0, self.centre.1);
                cells.push(SitePoint {
                    lat,
                    lon,
                    area_m2: self.area_m2,
                });
            }
            cells
        })
    }

    fn contains(&self, cell: (i32, i32)) -> bool {
        self.outline.contains(cell) && !self.holes.iter().any(|hole| hole.contains(cell))
    }

    /// The squares the part's box meets; its centre's alone across the antimeridian.
    fn squares(&self) -> Vec<Square> {
        let (low, high) = self
            .ring
            .iter()
            .fold((self.ring[0], self.ring[0]), |(low, high), &(x, y)| {
                ((low.0.min(x), low.1.min(y)), (high.0.max(x), high.1.max(y)))
            });
        if across_antimeridian(low.0, high.0) {
            return vec![Square::of_z30(self.centre.0, self.centre.1)];
        }
        let (north_west, south_east) =
            (Square::of_z30(low.0, high.1), Square::of_z30(high.0, low.1));
        (north_west.x..=south_east.x)
            .flat_map(|x| (north_west.y..=south_east.y).map(move |y| Square { x, y }))
            .collect()
    }
}

/// One field that emits.
struct Field<'a> {
    group_key: u64,
    name: String,
    label: &'static str,
    parts: Vec<Part>,
    area_m2: f64,
    record: Option<&'a RangeRecord>,
    shots_per_year: f64,
    period_shares: [f64; 3],
    sound: SoundPower,
}

/// The year's emitting military fields and, by square, the parts whose box meets it.
pub struct Fields<'a> {
    fields: Vec<Field<'a>>,
    by_square: HashMap<Square, Vec<(usize, usize)>>,
}

fn record_id(record: &RangeRecord) -> i64 {
    group_key(&[RECORD_KIND, &record.name]) as i64
}

/// A record's own outlines as rows; `square` keeps those whose first point lies in it (the square
/// that shows their outline), `None` all.
pub fn record_rows(ranges: &Ranges, square: Option<Square>) -> Vec<IndustrialRow> {
    let mut rows = Vec::new();
    for record in &ranges.records {
        for outline in &record.outlines {
            let [longitude, latitude] = outline[0];
            if square.is_some_and(|s| Square::of(point_piece(latitude, longitude).0) != s) {
                continue;
            }
            let ring = RangeRecord::ring(outline);
            let count = ring.len() as i64;
            let sum = ring.iter().fold((0i64, 0i64), |(x, y), &(gx, gy)| {
                (x + i64::from(gx), y + i64::from(gy))
            });
            rows.push(IndustrialRow {
                osm_kind: RECORD_KIND.into(),
                osm_id: record_id(record),
                centroid: ((sum.0 / count) as i32, (sum.1 / count) as i32),
                source_type: SOURCE_MILITARY_RANGE,
                site_subtype: 0,
                name: record.name.clone(),
                rated_power_kw: None,
                ring,
                holes: Vec::new(),
                area_m2: None,
                nace: None,
                tags: [("military".to_string(), "range".to_string())].into(),
                suppressed: false,
                source_id: 0,
            });
        }
    }
    rows
}

impl<'a> Fields<'a> {
    /// The year's fields: every mapped military row of the world, wherever its square, and the
    /// records.
    pub fn of_year(
        facilities: &crate::facilities::Dataset,
        ranges: &'a Ranges,
    ) -> Result<Self, String> {
        let rows = facilities.industrial_rows_of_type(SOURCE_MILITARY_RANGE)?;
        let rows = rows.into_iter().map(super::industry::row_of);
        Self::resolve(rows.collect::<Result<_, String>>()?, ranges)
    }

    /// The fields of every mapped military row of the world (`mapped`) and of the records.
    pub fn resolve(mapped: Vec<IndustrialRow>, ranges: &'a Ranges) -> Result<Self, String> {
        struct Site {
            name: String,
            label: &'static str,
            parts: Vec<Part>,
            area_m2: f64,
            of_record: bool,
        }
        // A field's key orders it among fields of one area: the same field wins in every build.
        let mut sites: BTreeMap<(String, i64), Site> = BTreeMap::new();
        for row in mapped.iter().chain(&record_rows(ranges, None)) {
            let label = match row.tags.get("military").map(String::as_str) {
                Some("range") => "military_range",
                Some("training_area") => "military_training_area",
                _ => continue,
            };
            if row.source_type != SOURCE_MILITARY_RANGE || row.suppressed {
                continue;
            }
            let Some(part) = Part::of(row) else { continue };
            let site = (sites.entry((row.osm_kind.clone(), row.osm_id))).or_insert(Site {
                name: String::new(),
                label,
                parts: Vec::new(),
                area_m2: 0.0,
                of_record: row.osm_kind == RECORD_KIND,
            });
            if site.name.is_empty() {
                site.name.clone_from(&row.name);
            }
            if !site.parts.iter().any(|known| known.ring == part.ring) {
                site.area_m2 += part.area_m2;
                site.parts.push(part);
            }
        }
        // The largest first: a field is a part of a record's field or of a larger emitting mapped
        // one that holds the centre of its largest part, and then silent.
        let mut order: Vec<(&(String, i64), &Site)> = sites.iter().collect();
        order.sort_by(|a, b| b.1.area_m2.total_cmp(&a.1.area_m2).then(a.0.cmp(b.0)));
        let centre = |site: &Site| {
            let largest = (site.parts.iter()).max_by(|a, b| a.area_m2.total_cmp(&b.area_m2));
            largest.expect("a site has a part").centre
        };
        let holds = |site: &Site, cell: (i32, i32)| site.parts.iter().any(|p| p.contains(cell));
        let mut emitting: Vec<(&(String, i64), &Site)> = Vec::new();
        for &(key, site) in &order {
            let part_of_another = !site.of_record
                && (order.iter())
                    .filter(|other| other.1.of_record)
                    .chain(&emitting)
                    .any(|other| other.0 != key && holds(other.1, centre(site)));
            if !part_of_another {
                emitting.push((key, site));
            }
        }
        // A record with a place is of the largest emitting mapped field that holds it.
        let mut record_of: HashMap<&(String, i64), &RangeRecord> = HashMap::new();
        for record in &ranges.records {
            let key = match record.place {
                None => (emitting.iter())
                    .find(|(key, _)| **key == (RECORD_KIND.to_string(), record_id(record)))
                    .map(|(key, _)| *key),
                Some([longitude, latitude]) => {
                    let place = degrees_to_z30(latitude, longitude);
                    (emitting.iter())
                        .find(|(_, site)| !site.of_record && holds(site, place))
                        .map(|(key, _)| *key)
                }
            };
            let key = key.ok_or(format!(
                "military-ranges: {}: no emitting field at its place",
                record.name
            ))?;
            if let Some(other) = record_of.insert(key, record) {
                return Err(format!(
                    "military-ranges: {} and {} are records of one field",
                    other.name, record.name
                ));
            }
        }
        let mut resolved = Fields {
            fields: Vec::new(),
            by_square: HashMap::new(),
        };
        let emitting: Vec<(String, i64)> = emitting.iter().map(|(key, _)| (*key).clone()).collect();
        let records: HashMap<(String, i64), &RangeRecord> = (record_of.into_iter())
            .map(|(key, record)| (key.clone(), record))
            .collect();
        for key in emitting {
            let site = sites.remove(&key).expect("an emitting site");
            let record = records.get(&key).copied();
            let shots_per_year = record.and_then(|r| r.shots_per_year).unwrap_or_else(|| {
                ranges.typical_shots_per_year * (site.area_m2 / ranges.typical_area_m2).min(1.0)
            });
            let class = record.map_or(SMALL_ARMS_CLASS, |r| r.weapons[0].as_str());
            let period_shares = record.and_then(|r| r.period_shares).unwrap_or(BY_DAY);
            let weapon = &ranges.weapons[class];
            let Some(sound) = shooting_sound_power(weapon, shots_per_year, period_shares)
                .filter(|sound| sound.loudest_dba() >= AUDIBILITY_FLOOR_DBA)
            else {
                continue;
            };
            let at = resolved.fields.len();
            for (part_at, part) in site.parts.iter().enumerate() {
                for square in part.squares() {
                    (resolved.by_square.entry(square).or_default()).push((at, part_at));
                }
            }
            resolved.fields.push(Field {
                group_key: group_key(&["industry", &key.0, &key.1.to_string()]),
                name: site.name,
                label: site.label,
                parts: site.parts,
                area_m2: site.area_m2,
                record,
                shots_per_year,
                period_shares,
                sound,
            });
        }
        Ok(resolved)
    }

    /// The points of every field in `square`, each with its share of its field's shots.
    pub fn convert(&self, square: Square, out: &mut Vec<Converted>) {
        for &(field_at, part_at) in self.by_square.get(&square).into_iter().flatten() {
            let field = &self.fields[field_at];
            let part = &field.parts[part_at];
            let owned =
                |point: &&SitePoint| Square::of(point_piece(point.lat, point.lon).0) == square;
            let points: Vec<SitePoint> = part.points().iter().filter(owned).copied().collect();
            let attribute = Attribute {
                layer: Layer::Industry,
                height_m: SHOT_HEIGHT_M,
                ground_percent: GROUND_FROM_TERRAIN,
                platform_half_width_m: 0.0,
                exclusion_radius_m: 0.0,
                footprint_id: 0,
                group_key: field.group_key,
                emission: field.sound.band_levels_db(),
                display: field.display(),
            };
            push_site_points(&points, field.area_m2, &attribute, out);
        }
    }
}

impl Field<'_> {
    /// The field's display: its shots a day by period and the share of each they sound (a second
    /// each), its record's words, and its area in km2 (the industrial area field holds 2,147 km2).
    fn display(&self) -> Vec<serde_json::Value> {
        let per_day = self
            .period_shares
            .map(|share| self.shots_per_year / 365.0 * share);
        let sounding: [f64; 3] =
            std::array::from_fn(|period| per_day[period] / (PERIOD_HOURS[period] * 3_600.0));
        let record = self.record;
        let weapons = record.map_or(SMALL_ARMS_CLASS.to_string(), |r| r.weapons.join(";"));
        fields(json!([
            self.name,
            self.label,
            null,
            null,
            0,
            null,
            null,
            (self.sound.loudest_dba() * 10.0).round() / 10.0,
            0,
            per_day.map(|shots| (shots * 100.0).round() / 100.0),
            displayed_duty(sounding),
            weapons,
            record.and_then(|r| r.firing_days),
            record.is_none_or(|r| r.shots_per_year.is_none()),
            record.map(|r| r.publisher.as_str()),
            record.map(|r| r.url.as_str()),
            record.and_then(|r| r.shots_from.as_deref()),
            (self.area_m2 / 1e4).round() / 100.0
        ]))
    }
}

#[cfg(test)]
#[path = "ranges_tests.rs"]
pub(crate) mod tests;
