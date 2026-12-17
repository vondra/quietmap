//! Open-air leisure facilities and shooting ranges as area sources 1.5 m
//! above the ground, in the Building layer as dev4 shows them: the area law over the polygon (a
//! node takes its class's reference footprint; a line is no area and emits from its centroid),
//! ranges by shots a year unless roofed (a civilian range's: a military one is the industrial
//! layer's, `ranges`). Motorsport and unknown classes are silent.
//! Parking serves the buildings around it: no more cars park and leave in a day in the street
//! strips around than the trip ends of those buildings made by cars that park on the street, nor in
//! the lots than those made by cars that park off it (houses' cars park on their plots, flats' and
//! visitors' mostly on the street, the rest in lots), each trip end parking once and each kind's
//! shared by its spaces; the car-park rate of every space taken is the most a space carries, and
//! all a space carries where the square's buildings are not mapped (at that rate a mountain hotel's
//! 127-space lot took 865 movements a day, where the roads to it carry 303 and 353 vehicles).
//! Driving to and from a space is the road traffic, not the parking's. A car park is heard in its
//! movements, a range in its shots and every other area in use, in their share of each period as
//! bells are: heard steady, 69 movements a day on a Prague villa street's strip read 1.96 sone,
//! more than the flights over it (1.16) and four times the 65 cars a day passing on the street
//! (0.50, 2026-10-18).

use super::cells::{
    AUDIBILITY_FLOOR_DBA, Site, Z30Ring, push_site_points, resolve_area_m2, site_points,
};
use super::facilities::{Tags, parse_tags};
use super::venues::{Seating, Venues};
use super::{Converted, displayed_duty, fields, group_key};
use crate::dev4::{Dev4, Square, z30_corner_degrees};
use crate::traffic::{GRID_SIDE, grid_cell, parking_shares};
use physics::bands::PERIOD_HOURS;
use physics::emission::leisure::*;
use physics::emission::shooting::{
    BY_DAY, CIVILIAN_SHOTS_PER_YEAR, shooting_sound_power, shooting_subtype,
};
use physics::emission::spectrum::SoundPower;
use serde_json::json;
use tiles::sources::{Attribute, GROUND_FROM_TERRAIN, Layer};

/// Voices and rackets on open ground.
const SOURCE_HEIGHT_M: f64 = 1.5;
/// Areas up to this emit from one point, larger ones from cells of this side (dev4).
const SINGLE_POINT_UP_TO_M2: f64 = 5_000.0;
const CELL_M: f64 = 75.0;
/// The area of a range with neither a stored area nor a ring.
const DEFAULT_RANGE_AREA_M2: f64 = 10_000.0;
/// dev4 `geometry_kind` of a line row (raceways and tracks).
const LINE_GEOMETRY: u8 = 2;
/// Street parking shares the trip ends of the cells within this many cells of its own (cells of
/// about 200 m: 3 x 3 of them) with the street parking spaces there.
const STREET_PARKING_REACH_CELLS: usize = 1;

/// One normalized leisure facility as the conversion reads it; tags are kept for shooting ranges only.
pub struct LeisureRow {
    pub osm_kind: String,
    pub osm_id: i64,
    pub centroid: (i32, i32),
    pub class: u8,
    pub name: String,
    pub ring: Z30Ring,
    pub area_m2: Option<f64>,
    pub is_line: bool,
    pub tags: Tags,
}

impl LeisureRow {
    /// The polygon the row emits over: none for a line.
    fn area_ring(&self) -> &[(i32, i32)] {
        if self.is_line { &[] } else { &self.ring }
    }
}

/// A row's sound power and area, a range's shots those of its discipline's class in `ranges`;
/// `None` when silent.
pub fn row_emission(
    row: &LeisureRow,
    ranges: &crate::source_tables::Ranges,
) -> Option<(SoundPower, f64)> {
    let (sound, area_m2) = if row.class == SHOOTING {
        let roofed = |key: &str| row.tags.get(key).is_some_and(|value| value != "no");
        if roofed("building") || roofed("indoor") {
            return None;
        }
        let details: Vec<&str> = row
            .tags
            .iter()
            .filter(|(key, _)| key.starts_with("shooting:"))
            .map(|(_, value)| value.as_str())
            .collect();
        let shooting = row.tags.get("shooting").map(String::as_str);
        let class = shooting_subtype(shooting, &details, &row.name).weapon_class()?;
        let weapon = &ranges.weapons[class];
        let sound = shooting_sound_power(weapon, CIVILIAN_SHOTS_PER_YEAR, BY_DAY)?;
        (
            sound,
            resolve_area_m2(row.area_m2, row.area_ring(), DEFAULT_RANGE_AREA_M2),
        )
    } else {
        let reference_m2 = leisure_profile(row.class)?.reference_area_m2;
        let area_m2 = resolve_area_m2(row.area_m2, row.area_ring(), reference_m2);
        (leisure_sound_power(row.class, area_m2)?, area_m2)
    };
    (sound.day_dba >= AUDIBILITY_FLOOR_DBA).then_some((sound, area_m2))
}

fn class_label(class: u8) -> &'static str {
    match class {
        PITCH => "sports_pitch",
        PADEL => "padel_court",
        TENNIS => "tennis_court",
        BASKETBALL => "ball_court",
        PLAYGROUND => "playground",
        POOL => "swimming_pool",
        OUTDOOR_SEATING => "outdoor_seating",
        STADIUM => "stadium",
        CAR_PARK => "car_park",
        CAR_PARK_STREET => "street_parking",
        SHOOTING => "shooting",
        ARTIFICIAL_TURF_PITCH => "artificial_turf_pitch",
        _ => "unknown",
    }
}

/// A mapped terrace this near a venue that seats guests outside is its terrace (m; `fetch/venues.py`
/// seats such a venue outside when untagged).
const TERRACE_OF_VENUE_M: f64 = 30.0;

/// Whether a mapped terrace at `place` belongs to a venue, whose guests the people converter seats
/// with its hours (the review of 2026-10-05, Codex B 11: both emitted, +1.1 dB); beside a venue
/// tagged with no outdoor seating it stays its own crowd.
fn terrace_of_a_venue(venues: &Venues, square: Square, (lat, lon): (f64, f64)) -> bool {
    square.with_neighbours().into_iter().any(|near| {
        venues.in_square(near.x, near.y).iter().any(|venue| {
            if venue.seating == Seating::No {
                return false;
            }
            let (dx, dy) = crate::geodesy::local_sphere_delta_m(lat, lon, venue.lat, venue.lon);
            dx.hypot(dy) <= TERRACE_OF_VENUE_M
        })
    })
}

/// A car park's spaces from its area.
fn parking_spaces(row: &LeisureRow, area_m2: f64) -> f64 {
    leisure_profile(row.class)
        .and_then(|profile| profile.m2_per_parking_space)
        .map_or(0.0, |per_space| area_m2 / per_space)
}

/// The parking spaces of one kind in a square (street strips or lots) against the trip ends of
/// its buildings that may park in them, both per grid cell.
struct ParkingBudget {
    trip_ends: Vec<f64>,
    spaces: Vec<f64>,
}

impl ParkingBudget {
    fn new(trip_ends: Vec<f64>) -> Self {
        let spaces = vec![0.0; trip_ends.len()];
        ParkingBudget { trip_ends, spaces }
    }

    /// The street strips' budget and the lots' of a grid of trip ends, each trip end parking once:
    /// each cell's trip ends times the shares of them made by cars that park on the street and in
    /// a lot (`crate::traffic::parking_shares`).
    fn street_and_lots(trip_ends: &[f32], shares: &[[f32; 2]]) -> (Self, Self) {
        let [street, lots] = [0, 1].map(|kind| {
            (trip_ends.iter().zip(shares))
                .map(|(&ends, share)| f64::from(ends) * f64::from(share[kind]))
                .collect()
        });
        (Self::new(street), Self::new(lots))
    }

    fn around(values: impl Fn(usize) -> f64, (row, column): (usize, usize)) -> f64 {
        let reach = STREET_PARKING_REACH_CELLS;
        let mut sum = 0.0;
        for r in row.saturating_sub(reach)..=(row + reach).min(GRID_SIDE - 1) {
            for c in column.saturating_sub(reach)..=(column + reach).min(GRID_SIDE - 1) {
                sum += values(r * GRID_SIDE + c);
            }
        }
        sum
    }

    /// The share of the car-park rate at `cell`: each nearby origin divides its trips among
    /// all the spaces within its reach, and a space carries at most the car-park rate.
    fn share(&self, cell: (usize, usize)) -> f64 {
        let movements_per_space = Self::around(
            |k| {
                // Each origin cell divides its budget among all spaces it can serve.
                let trips = self.trip_ends[k];
                if trips == 0.0 {
                    return 0.0;
                }
                // The origin's window holds this cell, so its spaces count among these.
                trips / Self::around(|j| self.spaces[j], (k / GRID_SIDE, k % GRID_SIDE))
            },
            cell,
        );
        (movements_per_space / PARKING_MOVEMENTS_PER_SPACE_DAY).min(1.0)
    }
}

/// Converts the leisure facilities of one square, its car parks bound by the trip ends of the
/// square's buildings under `traffic` when given (its buildings mapped); returns how many rows
/// emit.
pub fn convert(
    dev4: &Dev4,
    facilities: &crate::facilities::Dataset,
    square: Square,
    (traffic, venues, tables): (
        Option<&std::path::Path>,
        Option<&Venues>,
        &crate::source_tables::SourceTables,
    ),
    out: &mut Vec<Converted>,
) -> Result<usize, String> {
    let rows = read_rows(facilities, square)?;
    // A street strip takes the trip ends made by cars that park on the street, a lot those off it.
    let parking = rows
        .iter()
        .any(|row| matches!(row.class, CAR_PARK | CAR_PARK_STREET));
    let budgets = match traffic.filter(|_| parking) {
        Some(dir) => crate::traffic::read_grid(dir, square)?.map(|grid| -> Result<_, String> {
            let (mut street, mut lots) = ParkingBudget::street_and_lots(
                &grid,
                &parking_shares(&tables.trips, dev4, square)?,
            );
            for row in &rows {
                let budget = match row.class {
                    CAR_PARK_STREET => &mut street,
                    CAR_PARK => &mut lots,
                    _ => continue,
                };
                if let Some((_, area_m2)) = row_emission(row, &tables.ranges) {
                    let (r, c) = grid_cell(square, row.centroid);
                    budget.spaces[r * GRID_SIDE + c] += parking_spaces(row, area_m2);
                }
            }
            Ok((street, lots))
        }),
        None => None,
    }
    .transpose()?;
    let mut emitting = 0;
    {
        for row in rows {
            let Some((mut sound, area_m2)) = row_emission(&row, &tables.ranges) else {
                continue;
            };
            if row.class == OUTDOOR_SEATING
                && venues.is_some_and(|venues| {
                    let place = z30_corner_degrees(row.centroid.0, row.centroid.1);
                    terrace_of_a_venue(venues, square, place)
                })
            {
                continue;
            }
            let spaces = parking_spaces(&row, area_m2);
            let mut movements = spaces * PARKING_MOVEMENTS_PER_SPACE_DAY;
            let budget = budgets.as_ref().and_then(|(street, lots)| match row.class {
                CAR_PARK_STREET => Some(street),
                CAR_PARK => Some(lots),
                _ => None,
            });
            if let Some(budget) = budget {
                let share = budget.share(grid_cell(square, row.centroid));
                if share <= 0.0 {
                    continue;
                }
                sound.day_dba += 10.0 * share.log10();
                movements *= share;
                if sound.day_dba < AUDIBILITY_FLOOR_DBA {
                    continue;
                }
            }
            let site = Site {
                centroid: z30_corner_degrees(row.centroid.0, row.centroid.1),
                ring: row.area_ring(),
                area_m2,
                single_point_up_to_m2: SINGLE_POINT_UP_TO_M2,
                cell_m: CELL_M,
            };
            let decibels = (sound.day_dba * 10.0).round() / 10.0;
            let heard = heard_of(row.class, &sound, movements);
            let attribute = Attribute {
                layer: Layer::Building,
                height_m: SOURCE_HEIGHT_M,
                ground_percent: GROUND_FROM_TERRAIN,
                platform_half_width_m: 0.0,
                exclusion_radius_m: 0.0,
                footprint_id: 0,
                group_key: group_key(&["leisure", &row.osm_kind, &row.osm_id.to_string()]),
                emission: sound.band_levels_db(),
                display: fields(json!([
                    row.name,
                    class_label(row.class),
                    0.0,
                    0,
                    area_m2.round(),
                    "",
                    decibels,
                    (spaces > 0.0).then_some(movements),
                    heard.0,
                    heard.1
                ])),
            };
            push_site_points(&site_points(&site), area_m2, &attribute, out);
            emitting += 1;
        }
    }
    Ok(emitting)
}

/// How a row is heard in time: its events a day by period where it has events, and the share of
/// each period it sounds. A range in its shots, a second each at its single-shot energy level by
/// day (the level's reference second: a real shot is shorter, so a range reads somewhat loud); a
/// car park in its `movements` at a movement's power; any other area in use at its anchor.
fn heard_of(class: u8, sound: &SoundPower, movements: f64) -> (Option<[f64; 3]>, [f64; 3]) {
    let events = |per_day: f64, while_sounding_dba: f64| {
        let (events, duty) = heard_in_events(sound, per_day, while_sounding_dba);
        (Some(events), duty)
    };
    if class == SHOOTING {
        let per_day = CIVILIAN_SHOTS_PER_YEAR / 365.0;
        return events(
            per_day,
            sound.day_dba + 10.0 * (PERIOD_HOURS[0] * 3_600.0 / per_day).log10(),
        );
    }
    if movements > 0.0 {
        return events(movements, PARKING_MOVEMENT_DBA);
    }
    let in_use_db = leisure_profile(class).map_or(0.0, |profile| profile.in_use_db);
    (
        None,
        displayed_duty(sounding(sound, sound.day_dba + in_use_db)),
    )
}

/// The share of each period a source sounds at `while_sounding_dba`: its mean over that power.
fn sounding(sound: &SoundPower, while_sounding_dba: f64) -> [f64; 3] {
    let offsets = [0.0, sound.evening_offset_db, sound.night_offset_db];
    std::array::from_fn(|p| 10f64.powf((sound.day_dba + offsets[p] - while_sounding_dba) / 10.0))
}

/// A source of `per_day` events, each sounding at `while_sounding_dba`: its events by period as the
/// seconds they sound fall, and the share of each period they sound (rounded up, which under 0.1
/// events a day stretches them).
fn heard_in_events(
    sound: &SoundPower,
    per_day: f64,
    while_sounding_dba: f64,
) -> ([f64; 3], [f64; 3]) {
    let on = sounding(sound, while_sounding_dba);
    let hours: f64 = (0..3).map(|p| on[p] * PERIOD_HOURS[p]).sum();
    (
        std::array::from_fn(|p| per_day * on[p] * PERIOD_HOURS[p] / hours),
        displayed_duty(on),
    )
}

pub(crate) fn read_rows(
    facilities: &crate::facilities::Dataset,
    square: Square,
) -> Result<Vec<LeisureRow>, String> {
    use crate::facilities::{geometry, records::LEISURE};
    facilities
        .rows(square, LEISURE)?
        .into_iter()
        .filter(|row| row.operating_state != 2)
        .map(|row| {
            Ok(LeisureRow {
                osm_kind: row.osm_kind,
                osm_id: row.osm_id,
                centroid: geometry::grid_point(row.longitude, row.latitude),
                class: u8::try_from(row.activity).map_err(|e| e.to_string())?,
                name: row.name.unwrap_or_default(),
                ring: geometry::grid_ring(row.geometry.as_deref()).map_err(|e| e.to_string())?,
                area_m2: row.area_m2.filter(|v| *v > 0.0).map(f64::from),
                is_line: row.geometry_kind == LINE_GEOMETRY,
                tags: if row.activity == u16::from(SHOOTING) {
                    parse_tags(&row.osm_tags)
                } else {
                    Tags::new()
                },
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "leisure_tests.rs"]
mod tests;
