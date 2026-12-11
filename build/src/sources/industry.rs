//! Manifest-selected industrial, wind and solar facilities as point and area sound sources. A
//! military site is read here and emits by its shots, as a part of its field (`ranges`).

use super::cells::{
    AUDIBILITY_FLOOR_DBA, Site, Z30Ring, push_site_points, resolve_area_m2, ring_area_m2,
    site_points,
};
use super::facilities::{
    FacilityJoins, Tags, facility_share, is_gas_substation, is_solar_plant, parse_tags,
    plant_output_mw, substation_power,
};
use super::water::WaterTiles;
use super::{Converted, fields, group_key};
use crate::dev4::{Dev4, Square, degrees_to_z30, z30_corner_degrees};
use crate::rings::{RingIndex, across_antimeridian, z30_cells};
use crate::structures::building_footprints;

use physics::emission::industrial::*;
use physics::emission::spectrum::SoundPower;
use serde_json::json;
use std::collections::HashSet;
use tiles::sources::{Attribute, GROUND_FROM_TERRAIN, Layer};

/// Sites up to this area emit from one point, larger ones from cells of this side (dev4).
const SINGLE_POINT_UP_TO_M2: f64 = 5_000.0;
const CELL_M: f64 = 75.0;
/// The area of a site with neither a stored area nor a ring.
const DEFAULT_SITE_AREA_M2: f64 = 10_000.0;
/// How far outside a site's outline a building's centroid may lie while the building still holds a
/// point of the site (a hall across the site's edge).
const FOOTPRINT_REACH_M: f64 = 300.0;
/// The cells of the index the sites' reach marks: 2^14 z30 cells, about 600 m of Web Mercator.
const REACH_CELL_SHIFT: u32 = 14;

/// One normalized industrial facility as the conversion reads it; tags are kept for power and
/// military range rows.
pub struct IndustrialRow {
    pub osm_kind: String,
    pub osm_id: i64,
    pub centroid: (i32, i32),
    pub source_type: u8,
    pub site_subtype: u8,
    pub name: String,
    pub rated_power_kw: Option<f64>,
    pub ring: Z30Ring,
    pub holes: Vec<Z30Ring>,
    pub area_m2: Option<f64>,
    pub nace: Option<u16>,
    pub tags: Tags,
    pub suppressed: bool,
    pub source_id: u16,
}

impl IndustrialRow {
    /// The same identity for the site's sound and its display outline.
    pub fn group_key(&self) -> u64 {
        group_key(&["industry", &self.osm_kind, &self.osm_id.to_string()])
    }
}

/// What a row emits: its sound power, source height, display label, its site's area and whether
/// only its land emits ([`works_on_water`]).
#[derive(Debug, PartialEq)]
pub struct RowEmission {
    pub sound: SoundPower,
    pub height_m: f64,
    pub label: &'static str,
    pub area_m2: f64,
    pub land_only: bool,
}

/// A row's emission with the facility evidence of `joins`; `None` when silent: a military site
/// (`ranges`), a dead site
/// (`suppressed`), a gas station, a rail yard, a wind turbine or farm outline (`turbines`), an
/// inactive site, a transformer (its rating joins its substation), an unknown type, a solar
/// generator inside its plant (the plant emits) or an untagged solar node without a footprint.
pub fn row_emission(row: &IndustrialRow, joins: &FacilityJoins) -> Option<RowEmission> {
    let silent_type = matches!(
        row.source_type,
        SOURCE_RAIL_YARD | SOURCE_WIND_TURBINE | SOURCE_WIND_OUTLINE | SOURCE_INACTIVE
    ) || row.source_type >= SOURCE_TRANSFORMER;
    if row.suppressed || silent_type || is_gas_substation(&row.tags) {
        return None;
    }
    if row.source_type == SOURCE_SOLAR_FARM
        && !is_solar_plant(&row.tags)
        && joins.inside_solar_plant(row.centroid)
    {
        return None;
    }
    let solar = row.source_type == SOURCE_SOLAR_FARM || row.nace == Some(SOLAR_NACE);
    let substation = row.source_type == SOURCE_SUBSTATION;
    let nameplate_mw = plant_output_mw(&row.tags);
    // No default area may invent a footprint for an untagged solar node.
    let footprint = row.area_m2.is_some() || ring_area_m2(&row.ring).is_some();
    if solar && nameplate_mw.is_none() && row.rated_power_kw.is_none() && !footprint {
        return None;
    }
    let area_m2 = resolve_area_m2(row.area_m2, &row.ring, DEFAULT_SITE_AREA_M2);
    // Facility totals (a plant nameplate, a substation's rating) are shared by part area.
    let share_db = 10.0 * facility_share(&row.tags).log10();
    let (sound, height_m, label, land_only) = if solar {
        let unit_mw = row.rated_power_kw.map(|kw| kw / 1000.0);
        let mut sound = solar_farm_sound_power(nameplate_mw.or(unit_mw), area_m2);
        if nameplate_mw.is_some() {
            sound.day_dba += share_db;
        }
        (sound, 3.0, "solar_farm", false)
    } else if substation {
        let osm = (row.osm_kind.as_str(), row.osm_id);
        let (mva, class) = substation_power(&row.tags, &joins.substation_feed(osm, &row.ring));
        let mut sound = substation_sound_power(mva.unwrap_or_else(|| substation_class_mva(class)));
        sound.day_dba += share_db;
        (sound, 5.0, "substation", false)
    } else {
        let profile = row
            .nace
            .and_then(nace_profile)
            .or_else(|| subtype_profile(row.site_subtype))
            .unwrap_or_else(|| source_type_profile(row.source_type));
        let cap_m2 = sector_area_cap_m2(row.nace, row.site_subtype);
        (
            area_law_sound_power(&profile, area_m2, cap_m2),
            site_height_m(row),
            type_label(row.source_type),
            !works_on_water(row),
        )
    };
    (sound.day_dba >= AUDIBILITY_FLOOR_DBA).then_some(RowEmission {
        sound,
        height_m,
        label,
        area_m2,
        land_only,
    })
}

/// Whether a site works on water, so its area law holds there too: a quarry's or a mine's
/// dredgers, a sewage works' aerators, a shipyard's or a dock's basins. On any other site the
/// water is not worked: the Port of Vancouver's legal waters, mapped as a harbour, hummed over a
/// whole fjord. A solar farm's panels float and a substation is its rating, not its area: neither
/// is an area law.
fn works_on_water(row: &IndustrialRow) -> bool {
    matches!(row.source_type, SOURCE_QUARRY | SOURCE_WASTEWATER)
        || row.site_subtype == SUBTYPE_MINE
        || row
            .nace
            .is_some_and(|code| matches!(code / 100, 5 | 7 | 8 | 37))
        || matches!(
            row.tags.get("industrial").map(String::as_str),
            Some("shipyard" | "dock")
        )
}

/// Quarries 8 m; stacks, flares and plant of mining, refining, minerals, metals and power 10 m.
fn site_height_m(row: &IndustrialRow) -> f64 {
    if row.source_type == SOURCE_QUARRY {
        8.0
    } else if row
        .nace
        .is_some_and(|code| matches!(code / 100, 5 | 7 | 8 | 19 | 23 | 24 | 35))
    {
        10.0
    } else {
        5.0
    }
}

fn type_label(source_type: u8) -> &'static str {
    match source_type {
        SOURCE_QUARRY => "quarry",
        2 => "farm",
        3 => "factory",
        SOURCE_WASTEWATER => "wastewater",
        _ => "industrial_area",
    }
}

/// Converts the industrial rows of `target` and its neighbours; returns how many rows emit.
pub fn convert(
    dev4: &Dev4,
    facilities: &crate::facilities::Dataset,
    target: Square,
    water: &mut WaterTiles,
    out: &mut Vec<Converted>,
) -> Result<usize, String> {
    let mut rows = Vec::new();
    for square in target.with_neighbours() {
        rows.extend(mapped_rows(facilities, square)?);
    }
    let mut joins = FacilityJoins::default();
    for row in &rows {
        let osm = (row.osm_kind.as_str(), row.osm_id);
        joins.add_row(row.source_type, osm, row.centroid, &row.ring, &row.tags);
    }
    let emitting: Vec<_> = (rows.iter())
        .filter_map(|row| Some((row, row_emission(row, &joins)?)))
        .collect();
    // The buildings the sites' points may stand in: a point inside one emits from it as its own,
    // which does not screen it (the Clacton-Holland Haven sewage works' loudest point stood in an
    // unmapped hall, screened 16-24 dB every way; a quarter of the industrial sound of Essex, Prague
    // and the Ruhr stood in buildings, 2026-10-17).
    let mut reach = HashSet::new();
    for (row, _) in &emitting {
        let ((x0, y0), (x1, y1)) = site_reach(row);
        for cx in x0 >> REACH_CELL_SHIFT..=x1 >> REACH_CELL_SHIFT {
            for cy in y0 >> REACH_CELL_SHIFT..=y1 >> REACH_CELL_SHIFT {
                reach.insert((cx, cy));
            }
        }
    }
    let mut footprints = RingIndex::default();
    if !reach.is_empty() {
        let near =
            |(x, y): (i32, i32)| reach.contains(&(x >> REACH_CELL_SHIFT, y >> REACH_CELL_SHIFT));
        for square in target.with_neighbours() {
            building_footprints(dev4, square, &near, &mut footprints)?;
        }
    }
    for (row, emission) in &emitting {
        place(
            row,
            emission,
            &footprints,
            |lat, lon| water.share(lat, lon),
            out,
        )?;
    }
    Ok(emitting.len())
}

/// The z30 box of a site's outline (its centroid without one), widened by [`FOOTPRINT_REACH_M`].
fn site_reach(row: &IndustrialRow) -> ((i32, i32), (i32, i32)) {
    let (latitude, _) = z30_corner_degrees(row.centroid.0, row.centroid.1);
    let margin = z30_cells(FOOTPRINT_REACH_M, latitude);
    let points = row.ring.iter().chain(std::iter::once(&row.centroid));
    let (mut low, mut high) = (row.centroid, row.centroid);
    for &(x, y) in points {
        (low, high) = ((low.0.min(x), low.1.min(y)), (high.0.max(x), high.1.max(y)));
    }
    // An outline across the antimeridian would reach the long way round: its centroid alone.
    if across_antimeridian(low.0, high.0) {
        (low, high) = (row.centroid, row.centroid);
    }
    (
        (low.0.saturating_sub(margin), low.1.saturating_sub(margin)),
        (high.0.saturating_add(margin), high.1.saturating_add(margin)),
    )
}

/// The outlines of the industrial sites of `squares`: a building dev4 can only call a residential
/// block inside one is the site's, not a home (`building::convert`; the Clacton-Holland Haven
/// sewage works' hall was a block of flats with heat pumps, 2026-10-17); a rail yard's or a dead
/// site's buildings are not homes either. A wind farm's outline is farmland around its turbines:
/// its houses are homes.
pub fn site_outlines(
    facilities: &crate::facilities::Dataset,
    squares: &[Square],
) -> Result<RingIndex, String> {
    let mut rows = Vec::new();
    for &square in squares {
        rows.extend(mapped_rows(facilities, square)?);
    }
    Ok(site_outlines_from_rows(rows))
}

fn site_outlines_from_rows(rows: Vec<IndustrialRow>) -> RingIndex {
    let mut index = RingIndex::default();
    for (at, row) in rows.into_iter().enumerate() {
        if row.ring.len() >= 3
            && row.source_type != SOURCE_WIND_OUTLINE
            && row.source_type != SOURCE_MILITARY_RANGE
        {
            index.add(at as u64, vec![vec![row.ring]]);
        }
    }
    index
}

/// Pushes a site's points. Where only its land emits, each cell of an area site emits by its share
/// of land (`water_share` of a latitude and longitude), a site without land nothing, and the site's
/// sound power shown is what its land emits.
fn place(
    row: &IndustrialRow,
    emission: &RowEmission,
    footprints: &RingIndex,
    mut water_share: impl FnMut(f64, f64) -> Result<f64, String>,
    out: &mut Vec<Converted>,
) -> Result<(), String> {
    let centroid = z30_corner_degrees(row.centroid.0, row.centroid.1);
    let mut points = site_points(&Site {
        centroid,
        ring: &row.ring,
        area_m2: emission.area_m2,
        single_point_up_to_m2: SINGLE_POINT_UP_TO_M2,
        cell_m: CELL_M,
    });
    let mut sound_power_dba = emission.sound.day_dba;
    if points.len() > 1 && emission.land_only {
        let site_m2: f64 = points.iter().map(|point| point.area_m2).sum();
        for point in &mut points {
            point.area_m2 *= 1.0 - water_share(point.lat, point.lon)?;
        }
        points.retain(|point| point.area_m2 > 0.0);
        let land_m2: f64 = points.iter().map(|point| point.area_m2).sum();
        if points.is_empty() {
            return Ok(());
        }
        sound_power_dba += 10.0 * (land_m2 / site_m2).log10();
    }
    // The area shown is the mapped one (its tag, else its outline): a default is not data. A
    // site has no hub height or rating (a turbine's fields, `turbines`).
    let display = json!([
        row.name,
        emission.label,
        row.area_m2
            .or_else(|| ring_area_m2(&row.ring))
            .map(f64::round),
        row.nace.map(|code| format!("{code:04}")),
        points.len(),
        null,
        null,
        (sound_power_dba * 10.0).round() / 10.0,
        row.source_id
    ]);
    let attribute = Attribute {
        layer: Layer::Industry,
        height_m: emission.height_m,
        ground_percent: GROUND_FROM_TERRAIN,
        platform_half_width_m: 0.0,
        exclusion_radius_m: 0.0,
        footprint_id: 0,
        group_key: row.group_key(),
        emission: emission.sound.band_levels_db(),
        display: fields(display),
    };
    let own = |position: (i32, i32)| footprints.containing(position).unwrap_or(0);
    let first = out.len();
    push_site_points(&points, emission.area_m2, &attribute, out);
    for (piece, point) in out[first..].iter_mut().zip(&points) {
        piece.attribute.footprint_id = own(degrees_to_z30(point.lat, point.lon));
    }
    Ok(())
}

/// The industrial rows of `square` with an outline to show: the mapped ones and the military
/// records' own.
pub(crate) fn read_rows(
    facilities: &crate::facilities::Dataset,
    military: &crate::source_tables::Ranges,
    square: Square,
) -> Result<Vec<IndustrialRow>, String> {
    let mut rows = mapped_rows(facilities, square)?;
    rows.extend(super::ranges::record_rows(military, Some(square)));
    Ok(rows)
}

fn mapped_rows(
    facilities: &crate::facilities::Dataset,
    square: Square,
) -> Result<Vec<IndustrialRow>, String> {
    let rows = facilities.rows(square, crate::facilities::records::INDUSTRY)?;
    rows.into_iter().map(row_of).collect()
}

pub(crate) fn row_of(row: crate::facilities::records::Facility) -> Result<IndustrialRow, String> {
    // A port's tags tell a shipyard or a dock ([`works_on_water`]).
    let keep_tags = matches!(
        row.source_type,
        SOURCE_SOLAR_FARM | SOURCE_SUBSTATION | SOURCE_TRANSFORMER | SOURCE_MILITARY_RANGE
    ) || row.site_subtype == SUBTYPE_PORT;
    let mut rings = crate::facilities::geometry::grid_rings(row.geometry.as_deref())
        .map_err(|e| e.to_string())?;
    let ring = if rings.is_empty() {
        Vec::new()
    } else {
        rings.remove(0)
    };
    Ok(IndustrialRow {
        osm_kind: row.osm_kind,
        osm_id: row.osm_id,
        centroid: crate::facilities::geometry::grid_point(row.longitude, row.latitude),
        source_type: row.source_type,
        site_subtype: row.site_subtype,
        name: row.name.unwrap_or_default(),
        rated_power_kw: row
            .capacity
            .filter(|v| *v > 0.0 && row.capacity_unit == "kW"),
        ring,
        holes: rings,
        area_m2: row.area_m2.filter(|v| *v > 0.0).map(f64::from),
        nace: (row.activity > 0).then_some(row.activity),
        tags: if keep_tags {
            parse_tags(&row.osm_tags)
        } else {
            Tags::new()
        },
        suppressed: row.suppressed != 0 || row.operating_state == 2,
        source_id: row.source_id,
    })
}

#[cfg(test)]
#[path = "industry_tests.rs"]
mod tests;
