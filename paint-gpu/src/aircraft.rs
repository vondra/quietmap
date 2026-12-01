//! Aircraft box energies at the painter's lattice points on the card, the popup's box physics in f32.
//!
//! A square's boxes, decoded once (`DeviceFlightBoxes`), and per request its point's horizons and
//! its segments: one tile's boxes of one file and band, a block each (kernels/aircraft.cuh).

use crate::device::{Gpu, driver};
use crate::stream::upload_default;
use cudarc::driver::{CudaSlice, DeviceRepr, LaunchConfig};
use paint::flight_boxes::{FlightBoxes, FlightRequest, FlightWeight};
use paint::flights::{FlightSums, tiles_heard};
use paint::square::Square;
use physics::bands::{PERIOD_HOURS, PERIODS, energy};
use physics::doc29::atmosphere::receiver_impedance_db;
use physics::doc29::box_sums::INSTALLATION_SHARE_SLANTS_M;
use physics::doc29::boxes::average_length_m;
use physics::doc29::npd::{
    METRES_PER_FOOT, NPD_DISTANCES, NPD_DISTANCES_FT, NPD_LAST_DISTANCE_M, NPD_NEAREST_SLANT_M,
    TAIL_ANCHOR_M,
};
use physics::doc29::screening::{
    GRAZING_LOSS_DB, PATH_DIFFERENCE_SLOPE_PER_M, SCREENING_CAP_DB,
    SCREENING_CEILING_ABOVE_GROUND_M,
};
use popup::aircraft::boxes::{AIRCRAFT_REACH_M, box_passing};
use popup::aircraft::horizons::{
    BUILDING_SECTORS, HORIZON_BANDS, HORIZON_FLOATS, Horizons, TERRAIN_HORIZON_FLOATS,
    TERRAIN_SECTORS,
};
use popup::aircraft::{PASS_CLASS_DB, PASS_CLASSES, PASS_LOWEST_DB};
use rayon::prelude::*;
use tiles::aircraft::Group;

/// Threads of a batch's block (kernels/aircraft.cuh FLIGHT_THREADS).
const FLIGHT_THREADS: u32 = 128;
/// Points sharing one box tile per block (kernels/aircraft.cuh FLIGHT_TILE_POINTS).
const FLIGHT_TILE_POINTS: usize = 4;
/// Maximum boxes processed by one block so large tiles keep every multiprocessor busy.
const FLIGHT_BOX_CHUNK: u32 = 4096;
/// Doubles of one point's sums of a band (kernels/aircraft.cuh FLIGHT_SUMS): the energy per period,
/// then per period the passes' classes' energies, then their passing shares
/// (`popup::aircraft::FlightPasses`).
const SUMS: usize = PERIODS + 2 * PERIODS * PASS_CLASSES;

/// Bit flags packed into `DeviceFlightBox::flags`.
const BOX_FLAG_SCREENED: u32 = 1 << 0;
const BOX_FLAG_HELICOPTER: u32 = 1 << 1;
const BOX_FLAG_SILENT_SHIFT: u32 = 2;

/// kernels/aircraft.cuh FlightBox (centroids stored separately in `box_pos` for coalesced distance
/// filtering before reading box payloads).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct DeviceFlightBox {
    centroid_altitude_m: f64,
    sin_axis: f64,
    cos_axis: f64,
    gradient: f64,
    gradient_spread: f64,
    length_m: f64,
    passing: [f64; PERIODS],
    piece_length_m: [f32; PERIODS],
    levels_db: [[f32; NPD_DISTANCES]; PERIODS],
    tail_levels_db: [f32; PERIODS],
    lg_scaled_distance: [f32; NPD_DISTANCES],
    installation_shares: [[[f32; 3]; 2]; PERIODS],
    flags: u32,
    _pad: u32,
}

/// kernels/aircraft.cuh FlightPoint.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct DeviceFlightPoint {
    x: f64,
    y: f64,
    altitude_m: f64,
    horizons: u64,
    impedance_gain: f32,
    _pad: u32,
}

/// kernels/aircraft.cuh FlightBatch: up to `FLIGHT_TILE_POINTS` points sharing one box slice.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct DeviceFlightBatch {
    within_m: f64,
    first: u32,
    count: u32,
    weight: u32,
    point_count: u32,
    points: [u32; FLIGHT_TILE_POINTS],
    sums: [u32; FLIGHT_TILE_POINTS],
    coarse_m: f32,
    _pad: u32,
}

// SAFETY: plain records of f32, f64, u32 and u64 fields in the kernel's order (checked by
// `flight_struct_sizes` when the module loads).
unsafe impl DeviceRepr for DeviceFlightBox {}
unsafe impl DeviceRepr for DeviceFlightPoint {}
unsafe impl DeviceRepr for DeviceFlightBatch {}

/// Sizes of the records above, in kernels/aircraft.cuh flight_struct_sizes's order.
pub(crate) const FLIGHT_STRUCT_SIZES: [usize; 3] = [
    size_of::<DeviceFlightBox>(),
    size_of::<DeviceFlightPoint>(),
    size_of::<DeviceFlightBatch>(),
];

/// The Rust constants kernels/aircraft.cuh reads, rounded once to f32.
pub(crate) fn aircraft_constants() -> String {
    let logs: Vec<String> = NPD_DISTANCES_FT
        .iter()
        .map(|&ft| format!("{:?}f", ft.log10() as f32))
        .collect();
    let inv_diffs: Vec<String> = NPD_DISTANCES_FT
        .windows(2)
        .map(|pair| format!("{:?}f", (1.0 / (pair[1].log10() - pair[0].log10())) as f32))
        .collect();
    let seconds: Vec<String> = PERIOD_HOURS
        .iter()
        .map(|&hours| format!("{:?}", hours * 3_600.0))
        .collect();
    let define = |name: &str, value: f64| format!("#define {name} {:?}f\n", value as f32);
    let define_f64 = |name: &str, value: f64| format!("#define {name} {:?}\n", value);
    let inv_install_log_span =
        1.0 / (INSTALLATION_SHARE_SLANTS_M[1] / INSTALLATION_SHARE_SLANTS_M[0]).log10();
    let tail_spherical_db = 20.0 * (TAIL_ANCHOR_M / NPD_LAST_DISTANCE_M).log10();
    let inv_tail_span_m = 1.0 / (TAIL_ANCHOR_M - NPD_LAST_DISTANCE_M);
    [
        format!("#define NPD_DISTANCES {NPD_DISTANCES}\n"),
        format!(
            "__constant__ float LOG10_NPD_DISTANCES_FT[NPD_DISTANCES] = {{{}}};\n",
            logs.join(", ")
        ),
        format!(
            "__constant__ float INV_LOG10_NPD_DIFF[NPD_DISTANCES - 1] = {{{}}};\n",
            inv_diffs.join(", ")
        ),
        format!(
            "__constant__ double PERIOD_SECONDS_F64[PERIODS] = {{{}}};\n",
            seconds.join(", ")
        ),
        define("METRES_PER_FOOT", METRES_PER_FOOT),
        define("NPD_NEAREST_SLANT_M", NPD_NEAREST_SLANT_M),
        define("NPD_LAST_DISTANCE_M", NPD_LAST_DISTANCE_M),
        define("TAIL_SPHERICAL_DB", tail_spherical_db),
        define("INV_TAIL_SPAN_M", inv_tail_span_m),
        define("INSTALLATION_SHARE_NEAR_M", INSTALLATION_SHARE_SLANTS_M[0]),
        define("INV_LOG10_INSTALL_SPAN", inv_install_log_span),
        define("PATH_DIFFERENCE_SLOPE_PER_M", PATH_DIFFERENCE_SLOPE_PER_M),
        define("GRAZING_LOSS_DB", GRAZING_LOSS_DB),
        define("SCREENING_CAP_DB", SCREENING_CAP_DB),
        define_f64("AIRCRAFT_REACH_M_F64", AIRCRAFT_REACH_M),
        format!("#define HORIZON_BANDS {HORIZON_BANDS}\n"),
        format!("#define TERRAIN_SECTORS {TERRAIN_SECTORS}\n"),
        format!("#define BUILDING_SECTORS {BUILDING_SECTORS}\n"),
        format!("#define TERRAIN_HORIZON_FLOATS {TERRAIN_HORIZON_FLOATS}\n"),
        format!("#define FLIGHT_THREADS {FLIGHT_THREADS}\n"),
        format!("#define FLIGHT_TILE_POINTS {FLIGHT_TILE_POINTS}\n"),
        format!("#define FLIGHT_SUMS {SUMS}\n"),
        format!("#define BOX_FLAG_SCREENED {BOX_FLAG_SCREENED}u\n"),
        format!("#define BOX_FLAG_HELICOPTER {BOX_FLAG_HELICOPTER}u\n"),
        format!("#define BOX_FLAG_SILENT_SHIFT {BOX_FLAG_SILENT_SHIFT}u\n"),
        format!("#define PASS_CLASSES {PASS_CLASSES}\n"),
        define_f64("PASS_CLASS_DB_F64", PASS_CLASS_DB),
        define_f64("PASS_LOWEST_DB_F64", PASS_LOWEST_DB),
    ]
    .concat()
}

/// A square's listed boxes on the card: per aircraft tile, file and band where its boxes begin
/// and how many boxes were uploaded there.
pub struct DeviceFlightBoxes {
    box_pos: CudaSlice<f64>,
    boxes: CudaSlice<DeviceFlightBox>,
    first: Vec<[[u32; 2]; 2]>,
    counts: Vec<[[u32; 2]; 2]>,
}

impl DeviceFlightBoxes {
    /// Decodes and uploads every box `flight_boxes` lists.
    pub fn upload(gpu: &Gpu, square: &Square, flight_boxes: &FlightBoxes) -> Result<Self, String> {
        let mut first = Vec::with_capacity(square.aircraft.len());
        let mut counts = Vec::with_capacity(square.aircraft.len());
        let mut lists = Vec::new();
        let mut count = 0u32;
        for (tile, files) in square.aircraft.iter().zip(&flight_boxes.lists) {
            let mut tile_first = [[0u32; 2]; 2];
            let mut tile_counts = [[0u32; 2]; 2];
            for file in 0..2 {
                for band in 0..2 {
                    tile_first[file][band] = count;
                    if let Some(boxes) = [&tile.fine, &tile.far][file] {
                        let len = files[file][band].len() as u32;
                        tile_counts[file][band] = len;
                        lists.push((tile.tile, *boxes, &files[file][band]));
                        count += len;
                    }
                }
            }
            first.push(tile_first);
            counts.push(tile_counts);
        }
        let tile_m = [square.frame.east_m_per_unit, square.frame.north_m_per_unit];
        let pairs: Vec<([f64; 2], DeviceFlightBox)> = lists
            .par_iter()
            .flat_map_iter(|(tile, boxes, indices)| {
                indices.iter().map(move |&index| {
                    let record = boxes.aircraft_box(index);
                    let global = tile.global(record.place.centroid);
                    let [east_m, north_m] = square
                        .frame
                        .metres_of_steps([global.x as f64, global.y as f64]);
                    let (sin_axis, cos_axis) = record.axis_rad.sin_cos();
                    let f = |values: [f64; PERIODS]| values.map(|value| value as f32);
                    let mut flags = 0u32;
                    if record.centroid_altitude_m - record.place.ground_m
                        < SCREENING_CEILING_ABOVE_GROUND_M
                    {
                        flags |= BOX_FLAG_SCREENED;
                    }
                    if record.place.group == Group::Helicopter {
                        flags |= BOX_FLAG_HELICOPTER;
                    }
                    for (period, levels) in record.energy_db.iter().enumerate() {
                        if levels.iter().all(|&l| l == f64::NEG_INFINITY) {
                            flags |= 1u32 << (BOX_FLAG_SILENT_SHIFT + period as u32);
                        }
                    }
                    let length_m =
                        average_length_m(&record.energy_db, &record.piece_length_m).max(1.0);
                    (
                        [east_m, north_m],
                        DeviceFlightBox {
                            centroid_altitude_m: record.centroid_altitude_m,
                            sin_axis,
                            cos_axis,
                            gradient: record.gradient,
                            gradient_spread: record.gradient_spread,
                            length_m,
                            passing: box_passing(boxes, &record, tile_m),
                            piece_length_m: f(record.piece_length_m),
                            levels_db: record.energy_db.map(|levels| levels.map(|l| l as f32)),
                            tail_levels_db: f(record.tail_energy_db),
                            lg_scaled_distance: record.lg_scaled_distance.map(|l| l as f32),
                            installation_shares: record
                                .installation_shares
                                .map(|slants| slants.map(|shares| shares.map(|s| s as f32))),
                            flags,
                            _pad: 0,
                        },
                    )
                })
            })
            .collect();
        let mut box_pos = Vec::with_capacity(2 * pairs.len());
        let mut boxes = Vec::with_capacity(pairs.len());
        for ([east_m, north_m], b) in pairs {
            box_pos.push(east_m);
            box_pos.push(north_m);
            boxes.push(b);
        }
        let box_pos = upload_default(&gpu.device, &box_pos)?;
        let boxes = upload_default(&gpu.device, &boxes)?;
        Ok(DeviceFlightBoxes {
            box_pos,
            boxes,
            first,
            counts,
        })
    }
}

/// Key grouping segments that iterate over the exact same box slice with the same reach/weight so
/// up to `FLIGHT_TILE_POINTS` points load each `FlightBox` once.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct BatchKey {
    first: u32,
    count: u32,
    weight: u32,
    within_m_bits: u64,
    coarse_m_bits: u32,
}

impl Gpu {
    /// The flights of each request on the card (paint::flight_boxes::FlightBoxes::sums on the
    /// cores): per band its boxes' energy and passes.
    pub fn flight_sums(
        &self,
        square: &Square,
        flight_boxes: &FlightBoxes,
        device_boxes: &DeviceFlightBoxes,
        requests: &[FlightRequest],
    ) -> Result<Vec<[FlightSums; 2]>, String> {
        let coarse_m = flight_boxes.coarse_m as f32;
        // Each request whose boxes are heard: its point with its horizons, and its tile slices.
        type PreparedRequest = (Vec<f32>, Vec<(BatchKey, u32, u32)>);
        let prepared: Vec<Option<PreparedRequest>> = requests
            .par_iter()
            .enumerate()
            .map(|(slot, request)| -> Result<_, String> {
                let point = request.point;
                let heard = tiles_heard(square, point.position, request.within_m);
                if !flight_boxes.hears_any(&heard, request.weights) {
                    return Ok(None);
                }
                let horizons = Horizons::build(
                    &square.ground,
                    &square.obstacles,
                    point.position,
                    point.altitude_m,
                    point.own_footprint,
                )?;
                let mut floats = Vec::with_capacity(HORIZON_FLOATS);
                horizons.write_f32(&mut floats);
                let mut slices = Vec::new();
                for tile in heard {
                    for band in 0..2 {
                        let Some(weight) = request.weights[band] else {
                            continue;
                        };
                        let count = device_boxes.counts[tile.number][tile.file][band];
                        if count == 0 {
                            continue;
                        }
                        let key = BatchKey {
                            first: device_boxes.first[tile.number][tile.file][band],
                            count,
                            weight: match weight {
                                FlightWeight::One => 0,
                                FlightWeight::Far => 1,
                                FlightWeight::Near => 2,
                            },
                            within_m_bits: request.within_m.to_bits(),
                            coarse_m_bits: coarse_m.to_bits(),
                        };
                        slices.push((key, slot as u32, (2 * slot + band) as u32));
                    }
                }
                Ok(Some((floats, slices)))
            })
            .collect::<Result<_, String>>()?;
        let (mut horizons, mut points, mut slices) = (Vec::new(), Vec::new(), Vec::new());
        for (request, prepared) in requests.iter().zip(prepared) {
            let point = request.point;
            points.push(DeviceFlightPoint {
                x: point.position[0],
                y: point.position[1],
                altitude_m: point.altitude_m,
                horizons: horizons.len() as u64,
                impedance_gain: energy(receiver_impedance_db(point.altitude_m)) as f32,
                _pad: 0,
            });
            if let Some((floats, request_slices)) = prepared {
                horizons.extend(floats);
                slices.extend(request_slices);
            }
        }
        let mut sums = vec![[FlightSums::default(); 2]; requests.len()];
        if slices.is_empty() {
            return Ok(sums);
        }
        slices.sort_unstable_by_key(|&(key, point, _)| (key, point));
        let mut batches = Vec::new();
        let mut idx = 0;
        while idx < slices.len() {
            let key = slices[idx].0;
            let start = idx;
            while idx < slices.len() && slices[idx].0 == key {
                idx += 1;
            }
            for group in slices[start..idx].chunks(FLIGHT_TILE_POINTS) {
                let mut pt_ids = [0u32; FLIGHT_TILE_POINTS];
                let mut sum_ids = [0u32; FLIGHT_TILE_POINTS];
                for (j, &(_, pt, sum)) in group.iter().enumerate() {
                    pt_ids[j] = pt;
                    sum_ids[j] = sum;
                }
                let mut off = 0u32;
                while off < key.count {
                    let chunk = (key.count - off).min(FLIGHT_BOX_CHUNK);
                    batches.push(DeviceFlightBatch {
                        within_m: f64::from_bits(key.within_m_bits),
                        first: key.first + off,
                        count: chunk,
                        weight: key.weight,
                        point_count: group.len() as u32,
                        points: pt_ids,
                        sums: sum_ids,
                        coarse_m: f32::from_bits(key.coarse_m_bits),
                        _pad: 0,
                    });
                    off += chunk;
                }
            }
        }
        let device = &self.device;
        let horizons = upload_default(device, &horizons)?;
        let points = upload_default(device, &points)?;
        let batch_count = batches.len() as u32;
        let batches = upload_default(device, &batches)?;
        let totals = driver(device.alloc_zeros::<f64>(2 * SUMS * requests.len()))?;
        let stream = self.fork()?;
        let kernel = device
            .get_func("aircraft", "flight_sums")
            .ok_or("kernel flight_sums missing")?;
        let config = LaunchConfig {
            grid_dim: (batch_count, 1, 1),
            block_dim: (FLIGHT_THREADS, 1, 1),
            shared_mem_bytes: 0,
        };
        // SAFETY: every batch's boxes lie in `box_pos`/`boxes` (counted on upload), its points in
        // `points`, their horizons in `horizons`, their sums (SUMS doubles each) in `totals`, and
        // every device buffer is declared before `stream`.
        unsafe {
            stream.launch(
                kernel,
                config,
                (
                    &device_boxes.box_pos,
                    &device_boxes.boxes,
                    &points,
                    &horizons,
                    &batches,
                    &totals,
                ),
            )?;
        }
        let totals = stream.read_back(&totals)?;
        stream.finish()?;
        for (slot, request_sums) in sums.iter_mut().enumerate() {
            for (band, band_sums) in request_sums.iter_mut().enumerate() {
                let at = (2 * slot + band) * SUMS;
                for period in 0..PERIODS {
                    band_sums.energy[period] = totals[at + period];
                    let classes = at + PERIODS + period * PASS_CLASSES;
                    for class in 0..PASS_CLASSES {
                        band_sums.passes.energy[period][class] = totals[classes + class];
                        band_sums.passes.passing[period][class] =
                            totals[classes + PERIODS * PASS_CLASSES + class];
                    }
                }
            }
        }
        Ok(sums)
    }
}
