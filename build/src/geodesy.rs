//! Shared z30 grid, Web Mercator, longitude wrapping and local/great-circle distance helpers.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use tiles::geo::{GlobalSteps, MAX_LATITUDE_DEG, WGS84_A_M};

pub const WEB_MERCATOR_RADIUS_M: f64 = WGS84_A_M;
/// Full equatorial circumference, metres: 2·π·R.
pub const EARTH_CIRCUMFERENCE_M: f64 = 40_075_016.685_578_49;
/// The side of a dev4 z30 cell in Web Mercator metres: the circumference over 2^30. The largest
/// global coordinate, 2^30, stays below i32::MAX, so z30 is the finest grid a global int32 holds.
pub const Z30_QUANTUM_M: f64 = 0.037_322_767_717_044_72;

// Named metres-per-degree variants retained for byte-identical outputs across modules.
pub const METRES_PER_DEGREE_LAT_EQUATORIAL: f64 = 110_540.0;
pub const METRES_PER_DEGREE_LON_EQUATORIAL: f64 = 111_320.0;
pub const METRES_PER_DEGREE_SPHERE: f64 = 111_195.0;
pub const METRES_PER_DEGREE_WGS84_MEAN_LAT: f64 = 111_132.0;
pub const METRES_PER_DEGREE_APPROX: f64 = 111_000.0;

/// Inverse Web Mercator latitude in radians/degrees from EPSG:3857 northing `y_m`.
pub fn mercator_y_to_lat_rad(y_m: f64) -> f64 {
    2.0 * (y_m / WEB_MERCATOR_RADIUS_M).exp().atan() - FRAC_PI_2
}
pub fn mercator_y_to_lat_deg(y_m: f64) -> f64 {
    mercator_y_to_lat_rad(y_m).to_degrees()
}
pub fn mercator_to_lat_lon_deg(x_m: f64, y_m: f64) -> (f64, f64) {
    (
        mercator_y_to_lat_deg(y_m),
        (x_m / WEB_MERCATOR_RADIUS_M).to_degrees(),
    )
}
pub fn lat_lon_to_mercator_m(lat_deg: f64, lon_deg: f64) -> [f64; 2] {
    [
        WEB_MERCATOR_RADIUS_M * lon_deg.to_radians(),
        WEB_MERCATOR_RADIUS_M * (FRAC_PI_4 + lat_deg.to_radians() / 2.0).tan().ln(),
    ]
}

/// The nearest global int16 step to the centre of a dev4 z30 cell. dev4's z30 grid counts 2^30
/// cells from the south-west corner with y growing north; one step is exactly 8 cells.
pub fn z30_to_global(gx: i32, gy: i32) -> GlobalSteps {
    let x = (2 * i64::from(gx) + 9).div_euclid(16);
    let y = ((1i64 << 31) - 2 * i64::from(gy) + 7).div_euclid(16);
    GlobalSteps { x, y }
}

/// Web Mercator metres (EPSG:3857) of a dev4 z30 cell's south-west corner (dev4's
/// `grid_to_meters`).
pub fn z30_corner_mercator_m(gx: i32, gy: i32) -> [f64; 2] {
    [gx, gy].map(|g| (i64::from(g) - (1 << 29)) as f64 * Z30_QUANTUM_M)
}

/// `(latitude, longitude)` in degrees of a dev4 z30 cell's south-west corner, as dev4 decodes
/// centroids (`grid_cell_lonlat`).
pub fn z30_corner_degrees(gx: i32, gy: i32) -> (f64, f64) {
    let [x, y] = z30_corner_mercator_m(gx, gy);
    mercator_to_lat_lon_deg(x, y)
}

/// The dev4 z30 cell holding `(lat, lon)` degrees (dev4's `lonlat_to_grid`), latitude clamped to
/// the Mercator limit.
pub fn degrees_to_z30(lat: f64, lon: f64) -> (i32, i32) {
    let [x, y] = lat_lon_to_mercator_m(lat.clamp(-MAX_LATITUDE_DEG, MAX_LATITUDE_DEG), lon);
    let cell = |m: f64| ((m / Z30_QUANTUM_M).floor() as i64 + (1 << 29)) as i32;
    (cell(x), cell(y))
}

/// Fold a longitude into the one canonical interval used by stored points.
pub fn normalize_longitude(lon_deg: f64) -> f64 {
    if (-180.0..180.0).contains(&lon_deg) {
        lon_deg
    } else {
        (lon_deg + 180.0).rem_euclid(360.0) - 180.0
    }
}
pub fn wrapped_longitude_delta(from_deg: f64, to_deg: f64) -> f64 {
    normalize_longitude(to_deg - from_deg)
}
pub fn wrapped_longitude_midpoint(a_deg: f64, b_deg: f64) -> f64 {
    interpolate_longitude_short_arc(a_deg, b_deg, 0.5)
}
/// Canonical longitude at fraction `t` along the short source–receiver arc.
pub fn interpolate_longitude_short_arc(from_deg: f64, to_deg: f64, t: f64) -> f64 {
    normalize_longitude(from_deg + t * wrapped_longitude_delta(from_deg, to_deg))
}
pub fn m_per_deg_lon(lat_rad: f64) -> f64 {
    METRES_PER_DEGREE_LON_EQUATORIAL * lat_rad.cos().max(0.01)
}

/// Flat-earth distance in metres using equatorial degree lengths (accurate <0.3% at <50 km).
pub fn flat_dist(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let mid_lat = ((lat1 + lat2) / 2.0).to_radians();
    let dx = wrapped_longitude_delta(lon1, lon2) * m_per_deg_lon(mid_lat);
    let dy = (lat2 - lat1) * METRES_PER_DEGREE_LAT_EQUATORIAL;
    (dx * dx + dy * dy).sqrt()
}

/// Flat-earth distance in metres via `hypot` at the midpoint cosine (roads/rail matchers).
pub fn flat_hypot_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let cosine = ((lat1 + lat2) / 2.0 * PI / 180.0).cos();
    (wrapped_longitude_delta(lon1, lon2) * METRES_PER_DEGREE_LON_EQUATORIAL * cosine)
        .hypot((lat2 - lat1) * METRES_PER_DEGREE_LAT_EQUATORIAL)
}

/// East and north metres from `(from_lat, from_lon)` to `(to_lat, to_lon)` on the local sphere.
pub fn local_sphere_delta_m(from_lat: f64, from_lon: f64, to_lat: f64, to_lon: f64) -> (f64, f64) {
    let east = (to_lon - from_lon) * METRES_PER_DEGREE_SPHERE * from_lat.to_radians().cos();
    let north = (to_lat - from_lat) * METRES_PER_DEGREE_SPHERE;
    (east, north)
}

/// Local spherical distance in metres between `(lat, lon)` pairs using `METRES_PER_DEGREE_SPHERE`.
pub fn flat_dist_sphere(a: (f64, f64), b: (f64, f64)) -> f64 {
    let north = (b.0 - a.0) * METRES_PER_DEGREE_SPHERE;
    let east = (b.1 - a.1) * METRES_PER_DEGREE_SPHERE * (0.5 * (a.0 + b.0)).to_radians().cos();
    north.hypot(east)
}

/// Great-circle distance in metres on the IUGG mean Earth sphere (6,371,008.8 m).
pub fn great_circle_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let radians = PI / 180.0;
    let dlat = (lat2 - lat1) * radians;
    let dlon = wrapped_longitude_delta(lon1, lon2) * radians;
    let h = (dlat / 2.0).sin().powi(2)
        + (lat1 * radians).cos() * (lat2 * radians).cos() * (dlon / 2.0).sin().powi(2);
    2.0 * 6_371_008.8 * h.sqrt().min(1.0).asin()
}

/// Cumulative [`flat_dist`] metres along `[lat, lon]` points, starting at `first_m`. Left-to-right
/// additions only, so a reader continuing from a stored interior value reproduces the whole-way
/// prefix sums bit for bit.
pub fn cumulative_flat_metres(first_m: f64, points: &[[f64; 2]]) -> Vec<f64> {
    let mut metres = Vec::with_capacity(points.len());
    if points.is_empty() {
        return metres;
    }
    metres.push(first_m);
    for hop in points.windows(2) {
        metres
            .push(metres[metres.len() - 1] + flat_dist(hop[0][0], hop[0][1], hop[1][0], hop[1][1]));
    }
    metres
}

/// Euclidean distance from 2D `point` to the segment `a..b`.
pub fn point_to_segment_2d(point: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length_sq = dx * dx + dy * dy;
    let t = if length_sq > 0.0 {
        (((point[0] - a[0]) * dx + (point[1] - a[1]) * dy) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point[0] - a[0] - t * dx).hypot(point[1] - a[1] - t * dy)
}

/// Local-metre projection onto a segment on the shortest longitude arc, a degenerate segment
/// included: `(dist_m, lat, lon, t)`.
pub fn point_to_segment(
    point_lat: f64,
    point_lon: f64,
    start_lat: f64,
    start_lon: f64,
    end_lat: f64,
    end_lon: f64,
) -> (f64, f64, f64, f64) {
    let longitude_metres = m_per_deg_lon(((start_lat + end_lat) / 2.0).to_radians());
    let bx = wrapped_longitude_delta(start_lon, end_lon) * longitude_metres;
    let by = (end_lat - start_lat) * METRES_PER_DEGREE_LAT_EQUATORIAL;
    let px = wrapped_longitude_delta(start_lon, point_lon) * longitude_metres;
    let py = (point_lat - start_lat) * METRES_PER_DEGREE_LAT_EQUATORIAL;
    let squared_length = bx * bx + by * by;
    let fraction = if squared_length < 1e-10 {
        0.0
    } else {
        ((px * bx + py * by) / squared_length).clamp(0.0, 1.0)
    };
    (
        ((px - fraction * bx).powi(2) + (py - fraction * by).powi(2)).sqrt(),
        start_lat + fraction * (end_lat - start_lat),
        interpolate_longitude_short_arc(start_lon, end_lon, fraction),
        fraction,
    )
}
