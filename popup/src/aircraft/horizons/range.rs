//! A receiver's horizons prepared for repeated direction queries at one fixed range: what the map's
//! sums by direction ask (`paint/src/flight_directions.rs`).

use super::*;

/// `(range_m, height_m, height_m * query_range_m, receiver_to_edge_m, query_range_m - range_m)`.
#[derive(Clone, Copy, Default)]
struct PreparedEdge(f64, f64, f64, f64, f64);

#[inline]
fn max_path_difference_m(edges: &[PreparedEdge], up_m: f64, rs_m: f64) -> f64 {
    let mut best = f64::NEG_INFINITY;
    for &PreparedEdge(r, h, hr, re, rem) in edges {
        if hr > up_m * r {
            let d = re + rem.hypot(up_m - h) - rs_m;
            if d >= CAP_DELTA_M {
                return CAP_DELTA_M;
            }
            best = best.max(d);
        }
    }
    best
}

#[derive(Clone, Copy, Default)]
struct PreparedSector {
    edges: [PreparedEdge; HORIZON_BANDS],
    count: u8,
    max_up_m: f64,
}

/// A receiver's horizons prepared for repeated direction queries at one fixed `range_m`, producing
/// bit-identical obstructed gains to [`Horizons::loss_toward_sector_db`] + `energy(-loss_db)`.
pub struct RangeHorizons {
    range_m: f64,
    cap_gain: f64,
    terrain: [PreparedSector; TERRAIN_SECTORS],
    buildings: Box<[PreparedSector; BUILDING_SECTORS]>,
    bearing_max_up_m: [f64; TERRAIN_SECTORS],
}

impl Default for RangeHorizons {
    fn default() -> Self {
        let empty = PreparedSector {
            max_up_m: f64::NEG_INFINITY,
            ..Default::default()
        };
        RangeHorizons {
            range_m: 0.0,
            cap_gain: energy(-SCREENING_CAP_DB),
            terrain: [empty; TERRAIN_SECTORS],
            buildings: Box::new([empty; BUILDING_SECTORS]),
            bearing_max_up_m: [f64::NEG_INFINITY; TERRAIN_SECTORS],
        }
    }
}

impl RangeHorizons {
    pub fn prepare(&mut self, horizons: &Horizons, range_m: f64) {
        self.range_m = range_m;
        let prep = |edges: &[Option<Edge>; HORIZON_BANDS], steepest: f64| {
            let mut out = PreparedSector {
                max_up_m: f64::NEG_INFINITY,
                ..Default::default()
            };
            for e in edges.iter().flatten().filter(|e| e.range_m < range_m) {
                let h = e.tangent * e.range_m;
                let pe = PreparedEdge(
                    e.range_m,
                    h,
                    h * range_m,
                    e.range_m.hypot(h),
                    range_m - e.range_m,
                );
                out.edges[out.count as usize] = pe;
                out.count += 1;
            }
            if out.count > 0 {
                out.max_up_m = steepest * range_m;
            }
            out
        };
        let per = BUILDING_SECTORS / TERRAIN_SECTORS;
        for b in 0..TERRAIN_SECTORS {
            let (ts, bs) = (&horizons.terrain, &horizons.buildings);
            self.terrain[b] = prep(&ts.sectors[b], ts.steepest[b]);
            let mut bmax = self.terrain[b].max_up_m;
            for s in b * per..(b + 1) * per {
                let sec = prep(&bs.sectors[s], bs.steepest[s]);
                bmax = bmax.max(sec.max_up_m);
                self.buildings[s] = sec;
            }
            self.bearing_max_up_m[b] = bmax;
        }
    }

    /// Above this `up_m`, every sector of `bearing` has zero screening loss at `range_m`.
    #[inline]
    pub fn bearing_max_up_m(&self, bearing: usize) -> f64 {
        self.bearing_max_up_m[bearing]
    }

    /// Obstructed energy gains (`loss_db > 0`) for `bearing` across three ascending `(up_m,
    /// range_m.hypot(up_m))` askings and all 8 building sectors; returns `(count, min, max)`.
    pub fn bearing_gains(
        &self,
        bearing: usize,
        asked: &[(f64, f64); 3],
        gains: &mut [f64; 24],
    ) -> (usize, f64, f64) {
        let bearing_max = self.bearing_max_up_m[bearing];
        if self.range_m <= 1.0 || asked[0].0 >= bearing_max {
            return (0, 1.0, 0.0);
        }
        let (per, t) = (BUILDING_SECTORS / TERRAIN_SECTORS, &self.terrain[bearing]);
        let (mut obs, mut min_g, mut max_g) = (0usize, 1.0_f64, 0.0_f64);
        let gain_of = |d: f64| {
            if d >= CAP_DELTA_M {
                return Some(self.cap_gain);
            }
            let loss = path_difference_loss_db(d);
            (loss > 0.0).then(|| energy(-loss))
        };
        for &(up_m, rs_m) in asked {
            if up_m >= bearing_max {
                continue;
            }
            let td = if up_m < t.max_up_m {
                max_path_difference_m(&t.edges[..t.count as usize], up_m, rs_m)
            } else {
                f64::NEG_INFINITY
            };
            if td >= CAP_DELTA_M {
                gains[obs..obs + per].fill(self.cap_gain);
                obs += per;
                (min_g, max_g) = (min_g.min(self.cap_gain), max_g.max(self.cap_gain));
                continue;
            }
            let tg = (td != f64::NEG_INFINITY).then(|| gain_of(td)).flatten();
            for b in &self.buildings[bearing * per..(bearing + 1) * per] {
                let g = if up_m < b.max_up_m {
                    let bd = max_path_difference_m(&b.edges[..b.count as usize], up_m, rs_m);
                    if bd > td { gain_of(bd) } else { tg }
                } else {
                    tg
                };
                if let Some(g) = g {
                    gains[obs] = g;
                    obs += 1;
                    (min_g, max_g) = (min_g.min(g), max_g.max(g));
                }
            }
        }
        (obs, min_g, max_g)
    }
}
