//! What the buildings make of the roads nobody counts. Every building's daily vehicle trip ends
//! (its dwellings times its country's trips per dwelling, or its activity's trips by floor area:
//! dev4's rates) join the nearest road within 50 m. Down the local streets (residential, living,
//! service, unclassified) each trip end travels to the nearest main road along a shortest-path
//! tree, so a street carries what the buildings behind it make, at least what every street
//! draining into it carries (dev4 added a background of 327-590 vehicles a day to every street and
//! gave a whole street its busiest row). Which local streets are a shortcut between main roads,
//! shorter than the main roads' way between their junctions, is told apart ([`shortcut`]). The trip ends are also summed
//! per cell of the square: their sum around a road measures how much its surroundings generate.
//!
//! One file per square, `<out>/z9/<x>/<y>.traffic`: per row of the square's `roads.arrow` the
//! trip ends routed through it (NaN where the row is no local street of a tree), then per row
//! whether it is a shortcut, then the square's grid of trip ends.

pub(crate) mod hotel_trip_rate_fit;
pub(crate) mod preparation;
mod preparation_buildings;
pub(crate) mod preparation_model;
mod shortcut;

use crate::dev4::{Dev4, SQUARES_PER_AXIS, Square, Z30_QUANTUM_M, cell, column, require_stamp};
use crate::source_tables::TripRates;
use crate::structures::footprint_area_m2;
use arrow_array::cast::AsArray;
use arrow_array::types::{Float32Type, Int32Type, UInt8Type, UInt16Type};
use arrow_array::{Array, BinaryArray, Float32Array, Int32Array, Int64Array, UInt8Array};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};

/// Cells per side of a square's grid of trip ends (about 200 m at 50 degrees).
pub const GRID_SIDE: usize = 256;
/// z30 cells per z9 square side and per grid cell.
const SQUARE_Z30: i64 = 1 << 21;
const CELL_Z30: i64 = SQUARE_Z30 / GRID_SIDE as i64;
/// A building joins the nearest road within this distance (dev4's frontage).
const FRONTAGE_M: f64 = 50.0;
const MAGIC: &[u8; 8] = b"QMTRAF03";

/// dev4 road classes: the local streets a tree runs down; tracks carry nothing.
const LOCAL_CLASSES: [u8; 4] = [5, 6, 7, 9];
const TRACK_CLASS: u8 = 8;
/// dev4 access codes closed to motor vehicles (no, and dev4's other excluded code).
pub(crate) const CLOSED_ACCESS: [u8; 2] = [2, 4];
/// The access code of a road anyone may drive through (not private, destination, permissive,
/// customers, agricultural or forestry; a local one's own buildings' trips still route along it).
const OPEN_TO_ALL: u8 = 0;

/// Countries the table does not list.
const WORLD_TRIPS_PER_DWELLING: f64 = 3.68;

/// One road row as the tree reads it.
struct RoadRow {
    ends: [(i32, i32); 2],
    class: u8,
    length_m: f64,
    /// Open to motor vehicles; tunnels still connect the routing graph.
    open: bool,
    /// Under the ground: it routes, but no building beside its line joins it.
    tunnel: bool,
    country: u16,
    /// The roads' `oneway` code: 0 both ways, 2 against its geometry, else along it.
    direction: u8,
    /// The roads' `access` code (0 open, 1 private, 3 destination, 5 permissive, ...).
    access: u8,
}

impl RoadRow {
    fn local(&self) -> bool {
        LOCAL_CLASSES.contains(&self.class)
    }

    /// A local street of the trees: an open local row, counted or not (a count does not move
    /// what the buildings make, and the counted streets calibrate the trees).
    fn in_tree(&self) -> bool {
        self.open && self.local()
    }

    /// A row the trees drain into: an open main road.
    fn drains(&self) -> bool {
        self.open && self.class != TRACK_CLASS && !self.local()
    }
}

/// One building's daily trip ends before its country's trips per dwelling: dwellings, or trips.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BuildingLoad {
    at: (i32, i32),
    dwellings: f64,
    trips: f64,
}

/// A building of unknown use this small is a shed or a garage (m2).
const SHED_UP_TO_M2: f64 = 30.0;
/// A building of unknown use up to this footprint (m2) and storeys is a house: one or two
/// dwellings, not one per 80 m2 (dev4 counted a 200 m2 villa of three storeys as seven flats).
const HOUSE_UP_TO_M2: f64 = 250.0;
const HOUSE_UP_TO_STOREYS: u8 = 3;

/// The footprint of a building whose area is not mapped (m2).
const UNKNOWN_FOOTPRINT_M2: f64 = 100.0;

/// A building's storeys as the trips read them: its demand storeys, else its mapped floors, else one.
pub(crate) fn demand_storeys(storeys: Option<u8>, floors: Option<u8>) -> u8 {
    storeys.filter(|&count| count > 0).or(floors).unwrap_or(1)
}

/// An OSM building's mapped footprint (m2), when it is a positive area.
pub(crate) fn mapped_footprint_m2(area_m2: Option<f32>) -> Option<f64> {
    area_m2
        .filter(|area| area.is_finite() && *area > 0.0)
        .map(f64::from)
}

/// A building's gross floor (m2) as the trips read it: its footprint times its storeys.
pub(crate) fn gross_floor_m2(storeys: u8, area_m2: Option<f64>) -> f64 {
    area_m2.unwrap_or(UNKNOWN_FOOTPRINT_M2) * f64::from(storeys.max(1))
}

/// Trips by mapped use: dwellings per household, hotels by the year's fitted trips per floor
/// area, other uses by floor area or fixed fixtures. An unknown use is a shed, house or flats by
/// size.
pub(crate) fn building_load(
    tables: &TripRates,
    building_type: u8,
    storeys: u8,
    area_m2: Option<f64>,
) -> (f64, f64) {
    let footprint = area_m2.unwrap_or(UNKNOWN_FOOTPRINT_M2);
    let gfa = gross_floor_m2(storeys, area_m2);
    let dwellings =
        |per_dwelling: f64, cap: f64| ((gfa / per_dwelling).floor().max(1.0).min(cap), 0.0);
    use crate::codes::BuildingType;
    let kind = BuildingType::from_code(building_type);
    if kind == BuildingType::Residential && area_m2.is_some_and(|area| area < SHED_UP_TO_M2) {
        return (0.0, 0.0);
    }
    if kind == BuildingType::Residential
        && footprint <= HOUSE_UP_TO_M2
        && storeys <= HOUSE_UP_TO_STOREYS
    {
        return dwellings(150.0, 2.0);
    }
    let trips = |size: f64, per_100: f64, floor: f64, cap: f64| {
        (0.0, (size / 100.0 * per_100).clamp(floor, cap))
    };
    match kind {
        BuildingType::Commercial => trips(gfa, 12.0, 5.0, 3_000.0),
        BuildingType::Warehouse => trips(gfa, 1.6, 4.0, 1_500.0),
        BuildingType::School => trips(gfa, 0.46, 4.0, 368.0),
        BuildingType::Hospital => trips(gfa, 33.5, 20.0, 1_104.0),
        BuildingType::Worship => (0.0, 7.36),
        BuildingType::Hotel => trips(gfa, tables.hotel_trip_rate, 8.0, f64::INFINITY),
        BuildingType::ParkingStructure => (0.0, 3.68),
        BuildingType::Farm => trips(gfa, 1.84, 2.0, 184.0),
        BuildingType::Public => trips(gfa, 1.23, 2.0, 368.0),
        BuildingType::Silent => (0.0, 0.0),
        BuildingType::House => dwellings(120.0, 4.0),
        BuildingType::FoodRetail => trips(footprint, 30.0, 20.0, 20_000.0),
        BuildingType::Hospitality => trips(footprint, 30.0, 15.0, 2_000.0),
        BuildingType::Residential => dwellings(80.0, 200.0),
    }
}

fn trips_per_dwelling(tables: &TripRates, country_iso: u16) -> f64 {
    tables
        .dwelling_trips
        .get(country_iso.to_le_bytes())
        .copied()
        .unwrap_or(WORLD_TRIPS_PER_DWELLING)
}

/// A square's traffic file.
pub struct SquareTraffic {
    /// Per row of `roads.arrow`: the trip ends routed through it, NaN where the row is no local
    /// street of a tree.
    pub flows: Vec<f32>,
    /// Per row: a local street that is a shortcut between main roads ([`shortcut`]).
    pub shortcut: Vec<bool>,
    /// Trip ends per grid cell, rows from the north.
    pub grid: Vec<f32>,
}

impl SquareTraffic {
    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(grid_offset(self.flows.len()) + 4 * self.grid.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(self.flows.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(GRID_SIDE as u32).to_le_bytes());
        for flow in &self.flows {
            bytes.extend_from_slice(&flow.to_le_bytes());
        }
        bytes.extend(self.shortcut.iter().map(|&shortcut| u8::from(shortcut)));
        for value in &self.grid {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let header: &[u8; 16] = bytes
            .get(..16)
            .and_then(|head| head.try_into().ok())
            .ok_or("traffic: no header")?;
        let rows = rows_of(header, bytes.len() as u64)?;
        let side = GRID_SIDE;
        let floats = |from: usize, n: usize| -> Vec<f32> {
            bytes[from..from + 4 * n]
                .chunks_exact(4)
                .map(|chunk| f32::from_le_bytes(chunk.try_into().unwrap()))
                .collect()
        };
        Ok(SquareTraffic {
            flows: floats(16, rows),
            shortcut: bytes[16 + 4 * rows..grid_offset(rows)]
                .iter()
                .map(|&byte| byte != 0)
                .collect(),
            grid: floats(grid_offset(rows), side * side),
        })
    }
}

pub fn path(out: &Path, square: Square) -> PathBuf {
    out.join("z9")
        .join(square.x.to_string())
        .join(format!("{}.traffic", square.y))
}

/// The traffic file of a square, `None` when the square has none (no roads).
pub fn read(out: &Path, square: Square) -> Result<Option<SquareTraffic>, String> {
    let path = path(out, square);
    match std::fs::read(&path) {
        Ok(bytes) => SquareTraffic::decode(&bytes)
            .map(Some)
            .map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Where a traffic file's grid starts: after the header, one flow and one shortcut byte per row.
fn grid_offset(rows: usize) -> usize {
    16 + 5 * rows
}

/// The rows of a traffic file of this format by its header and its length in bytes: its magic,
/// the grid's side and the length its counts make (one check for the readers and for a resumed
/// build, which keeps only what the readers take).
fn rows_of(header: &[u8; 16], length: u64) -> Result<usize, String> {
    if &header[..8] != MAGIC {
        return Err("traffic: bad magic".into());
    }
    let count = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap()) as usize;
    let (rows, side) = (count(8), count(12));
    if side != GRID_SIDE || length != (grid_offset(rows) + 4 * side * side) as u64 {
        return Err("traffic: length does not match the counts".into());
    }
    Ok(rows)
}

/// The header of an open traffic file and its rows ([`rows_of`]).
fn file_rows(file: &mut std::fs::File) -> Result<usize, String> {
    use std::io::Read;
    let mut header = [0u8; 16];
    file.read_exact(&mut header)
        .map_err(|error| error.to_string())?;
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    rows_of(&header, length)
}

/// The grid of a square's traffic file alone (the rows' flows are not read).
pub fn read_grid(out: &Path, square: Square) -> Result<Option<Vec<f32>>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let path = path(out, square);
    let context = |error: std::io::Error| format!("{}: {error}", path.display());
    let mut file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(context(error)),
    };
    let rows = file_rows(&mut file).map_err(|error| format!("{}: {error}", path.display()))?;
    file.seek(SeekFrom::Start(grid_offset(rows) as u64))
        .map_err(context)?;
    let mut bytes = vec![0u8; 4 * GRID_SIDE * GRID_SIDE];
    file.read_exact(&mut bytes).map_err(context)?;
    Ok(Some(
        bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes(chunk.try_into().unwrap()))
            .collect(),
    ))
}

/// Builds the traffic files of `squares` (a square already written in this format is kept, so a
/// rerun resumes; one of an earlier format, which no reader takes, is written again); returns how
/// many it wrote.
pub fn build(
    tables: &TripRates,
    dev4: &Dev4,
    squares: &[Square],
    out: &Path,
) -> Result<usize, String> {
    std::fs::create_dir_all(out).map_err(|error| error.to_string())?;
    let written = squares
        .par_iter()
        .map(|&square| -> Result<usize, String> {
            let target = path(out, square);
            if written_in_this_format(&target) {
                return Ok(0);
            }
            let Some(traffic) = square_traffic(tables, dev4, square)? else {
                return Ok(0);
            };
            std::fs::create_dir_all(target.parent().expect("a square's directory"))
                .map_err(|error| error.to_string())?;
            let partial = target.with_extension("partial");
            std::fs::write(&partial, traffic.encode()).map_err(|error| error.to_string())?;
            std::fs::rename(&partial, &target).map_err(|error| error.to_string())?;
            Ok(1)
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(written.iter().sum())
}

/// Whether `target` is a traffic file the readers take ([`rows_of`]).
fn written_in_this_format(target: &Path) -> bool {
    std::fs::File::open(target).is_ok_and(|mut file| file_rows(&mut file).is_ok())
}

fn read_roads(dev4: &Dev4, square: Square) -> Result<Option<Vec<RoadRow>>, String> {
    let Some(table) = dev4.table(square, "roads.arrow")? else {
        return Ok(None);
    };
    require_stamp(&table, "grid", "z30")?;
    let mut rows = Vec::new();
    for batch in &table.batches {
        let get = |name: &str| crate::arrow_io::column_ref(batch, name);
        let i32s = |name| get(name).map(|c| c.as_primitive::<Int32Type>());
        let u8s = |name| get(name).map(|c| c.as_primitive::<UInt8Type>());
        let (sx, sy, ex, ey) = (
            i32s("start_gx")?,
            i32s("start_gy")?,
            i32s("end_gx")?,
            i32s("end_gy")?,
        );
        let (class, access, direction) = (u8s("road_class")?, u8s("access")?, u8s("oneway")?);
        let length = get("length_m")?.as_primitive::<Float32Type>();
        let tunnel = get("tunnel")?.as_boolean();
        let country = get("country_iso")?.as_primitive::<UInt16Type>();
        for row in 0..batch.num_rows() {
            rows.push(RoadRow {
                ends: [
                    (sx.value(row), sy.value(row)),
                    (ex.value(row), ey.value(row)),
                ],
                class: class.value(row),
                length_m: f64::from(length.value(row)),
                open: !CLOSED_ACCESS.contains(&access.value(row)),
                tunnel: tunnel.value(row),
                country: country.value(row),
                direction: direction.value(row),
                access: access.value(row),
            });
        }
    }
    Ok(Some(rows))
}

/// The buildings of `structures.arrow` (kind 0) at their emission centroid (else their centroid),
/// with dev4's demand storeys: OSM's with their type and area, and the footprints OSM lacks
/// (dev4's Overture-only screening stock, matched to OSM one to one at an IoU of 0.5, without an
/// OSM id, type or area) as buildings of unknown use of their outline's area. dev4's trip
/// generation skipped those: 2.1 of Bangkok's 2.3 million footprints, 2.5 of Mexico City's 2.7
/// million, against 3 % of Prague's floor (counted 2026-10-03).
fn read_buildings(
    tables: &TripRates,
    dev4: &Dev4,
    square: Square,
) -> Result<Vec<BuildingLoad>, String> {
    let Some(table) = dev4.table(square, "structures.arrow")? else {
        return Ok(Vec::new());
    };
    require_stamp(&table, "structures_contract", "structures_v5")?;
    let mut buildings = Vec::new();
    for batch in &table.batches {
        let bytes = |name: &str| column::<UInt8Array>(batch, name);
        let integers = |name: &str| column::<Int32Array>(batch, name);
        let (kinds, types, storeys, floors) = (
            bytes("kind")?,
            bytes("building_type")?,
            bytes("storeys")?,
            bytes("floors")?,
        );
        let envelopes = batch
            .column_by_name("envelope_class")
            .and_then(|c| c.as_any().downcast_ref::<UInt8Array>());
        let centroid = [integers("centroid_gx")?, integers("centroid_gy")?];
        let emission = [
            integers("emission_centroid_gx")?,
            integers("emission_centroid_gy")?,
        ];
        let ids = column::<Int64Array>(batch, "osm_id")?;
        let areas = column::<Float32Array>(batch, "area_m2")?;
        let outlines = column::<BinaryArray>(batch, "geom")?;
        for row in 0..batch.num_rows() {
            if kinds.value(row) != 0 {
                continue;
            }
            let osm = ids.is_valid(row);
            if !osm && !outlines.is_valid(row) {
                continue;
            }
            let [x, y] = if emission.iter().all(|values| values.is_valid(row)) {
                emission
            } else {
                centroid
            };
            let storey_count = demand_storeys(cell(storeys, row), cell(floors, row));
            let (building_type, area) = if osm {
                (
                    cell(types, row).unwrap_or(0),
                    mapped_footprint_m2(cell(areas, row)),
                )
            } else {
                let outdoor = envelopes.is_some_and(|env| !env.is_null(row) && env.value(row) == 0);
                (
                    if outdoor { 10 } else { 0 },
                    footprint_area_m2(outlines.value(row)),
                )
            };
            let (dwellings, trips) = building_load(tables, building_type, storey_count, area);
            if dwellings > 0.0 || trips > 0.0 {
                buildings.push(BuildingLoad {
                    at: (x.value(row), y.value(row)),
                    dwellings,
                    trips,
                });
            }
        }
    }
    Ok(buildings)
}

/// The share of households whose cars park on the street at home, in houses (up to four
/// dwellings to a building) and in blocks of flats. Dwellings relying on street parking in the
/// English Housing Survey 2009 (Figure 3.7): rural 6 %, rural residential 15 %, village centre
/// 17 %, suburban residential 28 %, other urban centre 59 %, city centre 52 %; cars parked on the
/// street at home in MiD 2017 (Figure 47): villages and small towns 8-11 %, metropolises 49 %.
/// Houses take the rural residential areas' share, flats the urban centres'; visits to shops and
/// offices the flats'.
const STREET_PARKING_HOUSES: f64 = 0.15;
const STREET_PARKING_FLATS: f64 = 0.55;
const HOUSE_UP_TO_DWELLINGS: f64 = 4.0;

/// Where the cars of a block of flats, or of the visitors to a shop or an office, park that do not
/// park on the street: off it, in a lot or a garage (a house's park on its plot).
const OFF_STREET_FLATS: f64 = 1.0 - STREET_PARKING_FLATS;

/// A building's trip ends as the grid counts them (its dwellings' at `trips_per_dwelling`, its
/// visits') and those of them made by cars that park on the street and in a lot: a house's
/// residents' cars park on its plot but for those on the street, a block of flats' and the
/// visitors' off the street in a lot.
fn parking_trip_ends(building: &BuildingLoad, trips_per_dwelling: f64) -> [f64; 3] {
    let residents = building.dwellings * trips_per_dwelling;
    let [street, lot] = if building.dwellings <= HOUSE_UP_TO_DWELLINGS {
        [STREET_PARKING_HOUSES, 0.0]
    } else {
        [STREET_PARKING_FLATS, OFF_STREET_FLATS]
    };
    [
        residents + building.trips,
        residents * street + building.trips * STREET_PARKING_FLATS,
        residents * lot + building.trips * OFF_STREET_FLATS,
    ]
}

/// Per grid cell of a square: the shares of its buildings' trip ends made by cars that park on the
/// street and in a lot, its dwellings' at its country's trips per dwelling as the grid's (the
/// square's country, `Dev4::square_country`); the flats' in a cell without buildings.
pub fn parking_shares(
    tables: &TripRates,
    dev4: &Dev4,
    square: Square,
) -> Result<Vec<[f32; 2]>, String> {
    let trips_per_dwelling = trips_per_dwelling(tables, dev4.square_country(square)?);
    let mut cells = vec![[0.0f64; 3]; GRID_SIDE * GRID_SIDE];
    for building in read_buildings(tables, dev4, square)? {
        let (row, column) = grid_cell(square, building.at);
        let cell = &mut cells[row * GRID_SIDE + column];
        for (sum, ends) in cell
            .iter_mut()
            .zip(parking_trip_ends(&building, trips_per_dwelling))
        {
            *sum += ends;
        }
    }
    Ok(cells
        .into_iter()
        .map(|[all, street, lot]| {
            if all > 0.0 {
                [(street / all) as f32, (lot / all) as f32]
            } else {
                [STREET_PARKING_FLATS as f32, OFF_STREET_FLATS as f32]
            }
        })
        .collect())
}

/// The cell of a square's grid (row from the north, column) a z30 point falls in, clamped to the
/// square.
pub fn grid_cell(square: Square, at: (i32, i32)) -> (usize, usize) {
    let (west, north) = (
        i64::from(square.x) * SQUARE_Z30,
        (i64::from(SQUARES_PER_AXIS) - i64::from(square.y)) * SQUARE_Z30,
    );
    let column = ((i64::from(at.0) - west) / CELL_Z30).clamp(0, GRID_SIDE as i64 - 1);
    let row = ((north - 1 - i64::from(at.1)) / CELL_Z30).clamp(0, GRID_SIDE as i64 - 1);
    (row as usize, column as usize)
}

/// Ground metres per z30 cell at a z30 northing (Web Mercator's scale).
fn metres_per_z30(gy: i32) -> f64 {
    let y_m = (i64::from(gy) - (1 << 29)) as f64 * Z30_QUANTUM_M;
    let latitude = 2.0 * (y_m / tiles::geo::WGS84_A_M).exp().atan() - std::f64::consts::FRAC_PI_2;
    Z30_QUANTUM_M * latitude.cos()
}

fn square_traffic(
    tables: &TripRates,
    dev4: &Dev4,
    square: Square,
) -> Result<Option<SquareTraffic>, String> {
    let Some(roads) = read_roads(dev4, square)? else {
        return Ok(None);
    };
    let buildings = read_buildings(tables, dev4, square)?;
    // Local metres: the square's mean scale is exact to 1 % across it.
    let scale = metres_per_z30(roads.first().map_or(1 << 29, |row| row.ends[0].1));
    let metres = |(gx, gy): (i32, i32)| [f64::from(gx) * scale, f64::from(gy) * scale];
    let loads = assign(tables, &roads, &buildings, scale, &metres);
    let (flows, shortcut) = trees(&roads, &loads);
    // The grid: every building's trip ends in its cell (rows from the north).
    let mut grid = vec![0f32; GRID_SIDE * GRID_SIDE];
    for building in &buildings {
        let country = loads.country_of(building);
        let trip_ends = building.dwellings * trips_per_dwelling(tables, country) + building.trips;
        let (row, column) = grid_cell(square, building.at);
        grid[row * GRID_SIDE + column] += trip_ends as f32;
    }
    Ok(Some(SquareTraffic {
        flows,
        shortcut,
        grid,
    }))
}

/// The buildings' trip ends per road row (each building on its nearest open road within the
/// frontage, any class but a track or a tunnel), and each building's country (its road's).
struct Loads {
    per_row: Vec<f64>,
    country: HashMap<(i32, i32), u16>,
    fallback_country: u16,
}

impl Loads {
    fn country_of(&self, building: &BuildingLoad) -> u16 {
        self.country
            .get(&building.at)
            .copied()
            .unwrap_or(self.fallback_country)
    }
}

fn assign(
    tables: &TripRates,
    roads: &[RoadRow],
    buildings: &[BuildingLoad],
    scale: f64,
    metres: &dyn Fn((i32, i32)) -> [f64; 2],
) -> Loads {
    let cell_z30 = (FRONTAGE_M / scale).ceil() as i64;
    let key = |(gx, gy): (i32, i32)| (i64::from(gx) / cell_z30, i64::from(gy) / cell_z30);
    let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
    for (index, row) in roads.iter().enumerate() {
        if !row.open || row.tunnel || row.class == TRACK_CLASS {
            continue;
        }
        let (a, b) = (key(row.ends[0]), key(row.ends[1]));
        for x in a.0.min(b.0) - 1..=a.0.max(b.0) + 1 {
            for y in a.1.min(b.1) - 1..=a.1.max(b.1) + 1 {
                grid.entry((x, y)).or_default().push(index as u32);
            }
        }
    }
    let fallback_country = roads
        .iter()
        .map(|row| row.country)
        .find(|&c| c != 0)
        .unwrap_or(0);
    let mut loads = Loads {
        per_row: vec![0.0; roads.len()],
        country: HashMap::new(),
        fallback_country,
    };
    for building in buildings {
        let p = metres(building.at);
        let mut best: Option<(f64, usize)> = None;
        for &index in grid.get(&key(building.at)).into_iter().flatten() {
            let row = &roads[index as usize];
            let (a, b) = (metres(row.ends[0]), metres(row.ends[1]));
            let distance =
                distance_to_segment([p[0] - a[0], p[1] - a[1]], [b[0] - a[0], b[1] - a[1]]);
            if distance <= FRONTAGE_M
                && best.is_none_or(|(d, i)| (distance, index as usize) < (d, i))
            {
                best = Some((distance, index as usize));
            }
        }
        if let Some((_, index)) = best {
            let country = roads[index].country;
            loads.country.insert(building.at, country);
            loads.per_row[index] +=
                building.dwellings * trips_per_dwelling(tables, country) + building.trips;
        }
    }
    loads
}

/// Distance from `p` to the segment from the origin to `d`.
fn distance_to_segment(p: [f64; 2], d: [f64; 2]) -> f64 {
    let length_sq = d[0] * d[0] + d[1] * d[1];
    let t = if length_sq > 1e-12 {
        ((p[0] * d[0] + p[1] * d[1]) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - t * d[0]).hypot(p[1] - t * d[1])
}

/// The service trees: per row the trip ends routed through it (NaN off the trees), and whether it
/// is a shortcut between main roads ([`shortcut`]).
fn trees(roads: &[RoadRow], loads: &Loads) -> (Vec<f32>, Vec<bool>) {
    let mut ids: HashMap<(i32, i32), u32> = HashMap::new();
    let mut node = |at: (i32, i32)| {
        let next = ids.len() as u32;
        *ids.entry(at).or_insert(next)
    };
    let ends: Vec<[u32; 2]> = roads
        .iter()
        .map(|row| [node(row.ends[0]), node(row.ends[1])])
        .collect();
    let nodes = ids.len();
    // Adjacency of the tree rows (CSR) and the nodes a tree drains into.
    let mut degree = vec![0u32; nodes + 1];
    let mut drain = vec![false; nodes];
    for (row, [a, b]) in roads.iter().zip(&ends) {
        if row.in_tree() {
            degree[*a as usize] += 1;
            degree[*b as usize] += 1;
        } else if row.drains() {
            drain[*a as usize] = true;
            drain[*b as usize] = true;
        }
    }
    let mut start = vec![0u32; nodes + 1];
    for n in 0..nodes {
        start[n + 1] = start[n] + degree[n];
    }
    let mut fill = start.clone();
    let mut incident = vec![0u32; start[nodes] as usize];
    for (index, (row, [a, b])) in roads.iter().zip(&ends).enumerate() {
        if row.in_tree() {
            for n in [*a, *b] {
                incident[fill[n as usize] as usize] = index as u32;
                fill[n as usize] += 1;
            }
        }
    }
    let incident_of =
        |n: u32| &incident[start[n as usize] as usize..start[n as usize + 1] as usize];
    let other = |index: u32, n: u32| {
        let [a, b] = ends[index as usize];
        if a == n { b } else { a }
    };
    // Multi-source Dijkstra from the drained nodes over the tree rows, by length; then each
    // component no drained node reached from its busiest junction (its trips go nowhere).
    let mut distance = vec![f64::INFINITY; nodes];
    let mut down = vec![u32::MAX; nodes];
    let mut heap = BinaryHeap::new();
    let mut search = |sources: &[u32], distance: &mut Vec<f64>, down: &mut Vec<u32>| {
        for &n in sources {
            distance[n as usize] = 0.0;
            heap.push(Reverse((Ordered(0.0), n)));
        }
        while let Some(Reverse((Ordered(d), u))) = heap.pop() {
            if d > distance[u as usize] {
                continue;
            }
            for &index in incident_of(u) {
                let v = other(index, u);
                let next = d + roads[index as usize].length_m.max(1.0);
                if next < distance[v as usize] {
                    distance[v as usize] = next;
                    down[v as usize] = index;
                    heap.push(Reverse((Ordered(next), v)));
                }
            }
        }
    };
    let drained: Vec<u32> = (0..nodes as u32)
        .filter(|&n| drain[n as usize] && !incident_of(n).is_empty())
        .collect();
    search(&drained, &mut distance, &mut down);
    for n in 0..nodes as u32 {
        if distance[n as usize].is_finite() || incident_of(n).is_empty() {
            continue;
        }
        // The unreached component of `n`: its busiest junction is its root.
        let mut component = vec![n];
        let mut seen = std::collections::HashSet::from([n]);
        let mut at = 0;
        while at < component.len() {
            let u = component[at];
            at += 1;
            for &index in incident_of(u) {
                let v = other(index, u);
                if seen.insert(v) {
                    component.push(v);
                }
            }
        }
        let root = *component
            .iter()
            .max_by_key(|&&u| (incident_of(u).len(), Reverse(u)))
            .expect("a component holds its first node");
        search(&[root], &mut distance, &mut down);
    }
    // Accumulate from the farthest node: each tree row carries its own buildings and what flows
    // into its far end.
    let mut flow: Vec<f64> = roads
        .iter()
        .enumerate()
        .map(|(index, row)| {
            if row.in_tree() {
                loads.per_row[index]
            } else {
                0.0
            }
        })
        .collect();
    let mut order: Vec<u32> = (0..nodes as u32)
        .filter(|&n| distance[n as usize].is_finite() && !incident_of(n).is_empty())
        .collect();
    order.sort_by(|&a, &b| {
        distance[b as usize]
            .total_cmp(&distance[a as usize])
            .then(a.cmp(&b))
    });
    for &u in &order {
        let mut inflow = 0.0;
        for &index in incident_of(u) {
            let v = other(index, u);
            // Equal-distance cross edges route their own load to one endpoint.
            if (distance[v as usize], v) > (distance[u as usize], u) {
                inflow += flow[index as usize];
            }
        }
        let parent = down[u as usize];
        if parent != u32::MAX {
            flow[parent as usize] += inflow;
        }
    }
    let in_tree: Vec<bool> = roads.iter().map(RoadRow::in_tree).collect();
    let flows = in_tree
        .iter()
        .zip(&flow)
        .map(|(&tree, &value)| if tree { value as f32 } else { f32::NAN })
        .collect();
    let graph: Vec<shortcut::ShortcutRow> = roads
        .iter()
        .zip(&ends)
        .map(|(row, &ends)| shortcut::ShortcutRow {
            ends,
            length_m: row.length_m,
            direction: row.direction,
            local: row.in_tree() && row.access == OPEN_TO_ALL,
            main: row.drains() && row.access == OPEN_TO_ALL,
        })
        .collect();
    (flows, shortcut::shortcut_rows(&graph, nodes))
}

/// A total order on finite distances for the heap.
#[derive(Clone, Copy, PartialEq)]
struct Ordered(f64);
impl Eq for Ordered {}
impl PartialOrd for Ordered {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Ordered {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// The trip ends of the grids of a square and its neighbours, summed around a point.
pub struct Surroundings {
    /// The trip ends of the 3 x 3 squares around `square` summed from their north-west corner:
    /// entry (r + 1, c + 1) holds every cell north and west of cell (r, c) inclusive, rows from
    /// the north (squares without a traffic file count none).
    sums: Vec<f64>,
    square: Square,
}

/// Cells per side of a square's neighbourhood.
const WINDOW: usize = 3 * GRID_SIDE;

impl Surroundings {
    /// The grids of `square`'s neighbourhood (squares without a traffic file count none).
    pub fn load(out: &Path, square: Square) -> Result<Self, String> {
        let mut grids = HashMap::new();
        for neighbour in square.with_neighbours() {
            if let Some(grid) = read_grid(out, neighbour)? {
                grids.insert(neighbour, grid);
            }
        }
        Ok(Self::from_grids(square, &grids))
    }

    pub(crate) fn from_grids(square: Square, grids: &HashMap<Square, Vec<f32>>) -> Self {
        let side = GRID_SIDE as i64;
        let world = i64::from(SQUARES_PER_AXIS);
        let mut cells = vec![0.0f64; WINDOW * WINDOW];
        for dy in -1i64..=1 {
            let y = i64::from(square.y) + dy;
            if !(0..world).contains(&y) {
                continue;
            }
            for dx in -1i64..=1 {
                let x = (i64::from(square.x) + dx).rem_euclid(world);
                let Some(grid) = grids.get(&Square {
                    x: x as u32,
                    y: y as u32,
                }) else {
                    continue;
                };
                let (row0, column0) = (((dy + 1) * side) as usize, ((dx + 1) * side) as usize);
                for r in 0..GRID_SIDE {
                    for c in 0..GRID_SIDE {
                        cells[(row0 + r) * WINDOW + column0 + c] =
                            f64::from(grid[r * GRID_SIDE + c]);
                    }
                }
            }
        }
        let stride = WINDOW + 1;
        let mut sums = vec![0.0f64; stride * stride];
        for r in 0..WINDOW {
            let mut row_sum = 0.0;
            for c in 0..WINDOW {
                row_sum += cells[r * WINDOW + c];
                sums[(r + 1) * stride + c + 1] = sums[r * stride + c + 1] + row_sum;
            }
        }
        Surroundings { sums, square }
    }

    /// The trip ends within `radius_m` (a square box) of the z30 point `at`, as far as the
    /// neighbourhood reaches.
    pub fn around(&self, at: (i32, i32), radius_m: f64) -> f64 {
        let reach = (radius_m / metres_per_z30(at.1) / CELL_Z30 as f64).round() as i64;
        let side = GRID_SIDE as i64;
        let world_columns = i64::from(SQUARES_PER_AXIS) * side;
        let column = i64::from(at.0) / CELL_Z30;
        let row_from_north =
            (i64::from(SQUARES_PER_AXIS) * SQUARE_Z30 - 1 - i64::from(at.1)) / CELL_Z30;
        // The neighbourhood's own coordinates: its north-west square's north-west cell is (0, 0).
        let column = (column - (i64::from(self.square.x) - 1) * side).rem_euclid(world_columns);
        let row = row_from_north - (i64::from(self.square.y) - 1) * side;
        let window = WINDOW as i64;
        let (r0, r1) = ((row - reach).max(0), (row + reach + 1).min(window));
        let (c0, c1) = ((column - reach).max(0), (column + reach + 1).min(window));
        if r0 >= r1 || c0 >= c1 {
            return 0.0;
        }
        let sum = |r: i64, c: i64| self.sums[r as usize * (WINDOW + 1) + c as usize];
        sum(r1, c1) - sum(r0, c1) - sum(r1, c0) + sum(r0, c0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(a: (i32, i32), b: (i32, i32), class: u8) -> RoadRow {
        RoadRow {
            ends: [a, b],
            class,
            length_m: 100.0,
            open: true,
            tunnel: false,
            country: u16::from_le_bytes(*b"CZ"),
            direction: 0,
            access: 0,
        }
    }

    fn loads(per_row: Vec<f64>) -> Loads {
        Loads {
            per_row,
            country: HashMap::new(),
            fallback_country: 0,
        }
    }

    #[test]
    fn a_cul_de_sac_carries_its_houses_and_its_access_street_all_behind_it() {
        // Main road 0-1; a street 1-2-3 off it with a branch 2-4.
        let roads = vec![
            row((0, 0), (1, 0), 3),
            row((1, 0), (2, 0), 5),
            row((2, 0), (3, 0), 5),
            row((2, 0), (2, 1), 5),
        ];
        let (flows, shortcut) = trees(&roads, &loads(vec![500.0, 10.0, 20.0, 30.0]));
        assert!(flows[0].is_nan());
        assert_eq!(&flows[1..], &[60.0, 20.0, 30.0]);
        assert_eq!(
            shortcut, [false; 4],
            "a cul-de-sac and its branch are no shortcut"
        );
    }

    #[test]
    fn a_street_between_two_points_equally_far_from_the_main_road_drains_once() {
        // Main road 0-1; streets 1-2 and 1-3, and 2-3 joining their ends, both 100 m from 1: the
        // joining street's trips reach the main road, through one of the two, not lost.
        let roads = vec![
            row((0, 0), (1, 0), 3),
            row((1, 0), (2, 0), 5),
            row((1, 0), (1, 1), 5),
            row((2, 0), (1, 1), 5),
        ];
        let (flows, _) = trees(&roads, &loads(vec![500.0, 10.0, 20.0, 30.0]));
        assert_eq!(flows[1] + flows[2], 60.0);
    }

    #[test]
    fn a_street_between_two_main_roads_drains_each_trip_once() {
        // Two main roads, a street 1-2-3 joining them, a cul-de-sac 2-5.
        let roads = vec![
            row((0, 0), (1, 0), 2),
            row((3, 0), (4, 0), 2),
            row((1, 0), (2, 0), 5),
            row((2, 0), (3, 0), 5),
            row((2, 0), (2, 5), 5),
        ];
        let (flows, shortcut) = trees(&roads, &loads(vec![0.0, 0.0, 4.0, 4.0, 10.0]));
        assert_eq!(
            shortcut,
            [false, false, true, true, false],
            "the street joins two main roads that do not meet"
        );
        // Node 2 lies 100 m from both ends: its trips drain to one of them, never both.
        assert_eq!(flows[4], 10.0);
        assert!((flows[2] + flows[3] - 18.0).abs() < 1e-9);
    }

    #[test]
    fn homes_and_shops_make_dev4s_trips() {
        let tables = &crate::source_tables::SourceTables::test_fixture().trips;
        assert_eq!(building_load(tables, 11, 2, Some(150.0)), (2.0, 0.0));
        assert_eq!(building_load(tables, 0, 4, Some(400.0)), (20.0, 0.0));
        assert_eq!(
            building_load(tables, 0, 3, Some(200.0)),
            (2.0, 0.0),
            "a villa"
        );
        assert_eq!(
            building_load(tables, 0, 1, Some(120.0)),
            (1.0, 0.0),
            "a house"
        );
        assert_eq!(
            building_load(tables, 0, 1, Some(18.0)),
            (0.0, 0.0),
            "a garage"
        );
        assert_eq!(building_load(tables, 1, 2, Some(500.0)), (0.0, 120.0));
        // A hotel of 3,000 m2 has 35 rooms of 85.4 m2: 2.45 trips each; one of 90,000 m2 its 1,054.
        let (_, hotel) = building_load(tables, 6, 3, Some(1_000.0));
        assert!((hotel - 3_000.0 / 85.4 * 2.45).abs() < 0.1, "{hotel}");
        let (_, resort) = building_load(tables, 6, 9, Some(10_000.0));
        assert!((resort - 90_000.0 / 85.4 * 2.45).abs() < 3.0, "{resort}");
        assert_eq!(building_load(tables, 10, 1, Some(20.0)), (0.0, 0.0));
        assert_eq!(trips_per_dwelling(tables, u16::from_le_bytes(*b"AT")), 3.4);
    }

    /// The neighbourhood's box sums match adding the cells one by one, across the square edges
    /// and the antimeridian, and stop at the neighbourhood's edge.
    #[test]
    fn surroundings_sum_boxes_like_cell_by_cell() {
        let square = Square { x: 0, y: 200 };
        let mut grids = HashMap::new();
        for neighbour in square.with_neighbours() {
            let grid: Vec<f32> = (0..GRID_SIDE * GRID_SIDE)
                .map(|k| ((k * 7 + neighbour.x as usize * 13 + neighbour.y as usize) % 11) as f32)
                .collect();
            grids.insert(neighbour, grid);
        }
        let around = Surroundings::from_grids(square, &grids);
        let brute = |at: (i32, i32), radius_m: f64| {
            let reach = (radius_m / metres_per_z30(at.1) / CELL_Z30 as f64).round() as i64;
            let column = i64::from(at.0) / CELL_Z30;
            let row = (i64::from(SQUARES_PER_AXIS) * SQUARE_Z30 - 1 - i64::from(at.1)) / CELL_Z30;
            let side = GRID_SIDE as i64;
            let world_columns = i64::from(SQUARES_PER_AXIS) * side;
            let mut sum = 0.0;
            for r in row - reach..=row + reach {
                for c in column - reach..=column + reach {
                    let c = c.rem_euclid(world_columns);
                    let cell_square = Square {
                        x: (c / side) as u32,
                        y: (r / side) as u32,
                    };
                    if let Some(grid) = grids.get(&cell_square) {
                        sum += f64::from(grid[(r % side * side + c % side) as usize]);
                    }
                }
            }
            sum
        };
        let north = (i64::from(SQUARES_PER_AXIS) - 200) * SQUARE_Z30;
        for (dx, dy, radius) in [
            (3, 5, 1_000.0),
            (250, 3, 5_000.0),
            (2, 250, 15_000.0),
            (128, 128, 50_000.0),
        ] {
            let at = (
                (dx * CELL_Z30) as i32 + 1,
                (north - dy * CELL_Z30 - 1) as i32,
            );
            let (fast, slow) = (around.around(at, radius), brute(at, radius));
            assert!(
                (fast - slow).abs() < 1e-6,
                "{dx} {dy} {radius}: {fast} vs {slow}"
            );
        }
    }

    /// A villa's residents' cars park on its plot (15 % on the street, none in a lot), a block of
    /// flats' cars and a shop's visitors mostly on the street (55 %), the rest in a lot; a
    /// dwelling's trips at its country's rate, Czechia's 3.4 a day as China's 1.38.
    #[test]
    fn houses_park_on_their_plots_and_flats_on_the_street() {
        let tables = &crate::source_tables::SourceTables::test_fixture().trips;
        let load = |(dwellings, trips)| BuildingLoad {
            at: (0, 0),
            dwellings,
            trips,
        };
        let close = |got: [f64; 3], want: [f64; 3]| {
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
                "{got:?} {want:?}"
            )
        };
        let villa = load(building_load(tables, 0, 3, Some(200.0)));
        assert_eq!((villa.dwellings, villa.trips), (2.0, 0.0));
        close(parking_trip_ends(&villa, 3.4), [6.8, 6.8 * 0.15, 0.0]);
        let flats = load(building_load(tables, 0, 5, Some(600.0)));
        assert_eq!(flats.dwellings, 37.0);
        close(
            parking_trip_ends(&flats, 1.38),
            [37.0 * 1.38, 37.0 * 1.38 * 0.55, 37.0 * 1.38 * 0.45],
        );
        let shop = load(building_load(tables, 1, 2, Some(500.0)));
        assert_eq!((shop.dwellings, shop.trips), (0.0, 120.0));
        close(parking_trip_ends(&shop, 1.38), [120.0, 66.0, 54.0]);
    }

    #[test]
    fn traffic_files_round_trip() {
        let traffic = SquareTraffic {
            flows: vec![1.5, f32::NAN, 7.0],
            shortcut: vec![true, false, false],
            grid: (0..GRID_SIDE * GRID_SIDE).map(|i| i as f32).collect(),
        };
        let back = SquareTraffic::decode(&traffic.encode()).unwrap();
        assert_eq!(back.flows[0], 1.5);
        assert!(back.flows[1].is_nan());
        assert_eq!(back.shortcut, traffic.shortcut);
        assert_eq!(back.grid, traffic.grid);
        // The grid alone, as the sources read it from the file.
        let out = std::env::temp_dir().join(format!("qm-traffic-grid-{}", std::process::id()));
        let square = Square { x: 1, y: 2 };
        let file = path(&out, square);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, traffic.encode()).unwrap();
        assert_eq!(read_grid(&out, square).unwrap().unwrap(), traffic.grid);
        // A file of the format before, a cut one and one with bytes after its grid are no traffic
        // files to resume from or read: a resumed build writes them again.
        assert!(written_in_this_format(&file));
        let mut earlier = traffic.encode();
        earlier[..8].copy_from_slice(b"QMTRAF02");
        let mut longer = traffic.encode();
        longer.push(0);
        for bytes in [earlier, traffic.encode()[..8].to_vec(), longer] {
            std::fs::write(&file, bytes).unwrap();
            assert!(!written_in_this_format(&file));
            assert!(read(&out, square).is_err() && read_grid(&out, square).is_err());
        }
        std::fs::remove_dir_all(&out).unwrap();
    }

    /// A building over a tunnel joins the street beside it, not the road under the ground.
    #[test]
    fn a_building_over_a_tunnel_joins_its_street() {
        let tables = &crate::source_tables::SourceTables::test_fixture().trips;
        let tunnel = RoadRow {
            tunnel: true,
            ..row((0, 0), (1_000, 0), 2)
        };
        let roads = vec![tunnel, row((0, 300), (1_000, 300), 5)];
        let buildings = [BuildingLoad {
            at: (500, 50),
            dwellings: 2.0,
            trips: 0.0,
        }];
        let metres = |(x, y): (i32, i32)| [f64::from(x) * 0.1, f64::from(y) * 0.1];
        let loads = assign(tables, &roads, &buildings, 0.1, &metres);
        assert_eq!(loads.per_row[0], 0.0);
        assert!(loads.per_row[1] > 0.0);
    }
}
