//! Horizon edges: the steepest edge of a band wins, only edges nearer than the aircraft screen,
//! and the loss is the kernel's single-edge loss.

use super::*;

#[test]
fn sectors_and_bands_follow_direction_and_range() {
    assert_eq!(sector_of([1.0, 0.001, 0.0], 32), 0);
    assert_eq!(sector_of([0.0, 1.0, 0.0], 32), 8);
    assert_eq!(sector_of([-1.0, -0.001, 0.0], 32), 16);
    assert_eq!(sector_of([0.001, -1.0, 0.0], 256), 192);
    assert_eq!(sector_of([1.0, -0.001, 0.0], 256), 255);
    assert_eq!(band_of(30.0, &TERRAIN_BAND_LIMITS_M), 0);
    assert_eq!(band_of(750.0, &TERRAIN_BAND_LIMITS_M), 1);
    assert_eq!(band_of(9_000.0, &TERRAIN_BAND_LIMITS_M), 5);
    let east = sector_direction(0, 32);
    assert!(east[0] > 0.99 && east[1] > 0.0);
}

/// A ridge 40 m high 1 km east screens a low aircraft 5 km east, not one 5 km west nor one before
/// the ridge; the steeper of two edges in one band is kept.
#[test]
fn an_edge_screens_only_what_lies_behind_it() {
    let mut edges: SectorEdges<6> = SectorEdges::new(TERRAIN_SECTORS);
    edges.offer(
        0,
        1,
        Edge {
            range_m: 900.0,
            tangent: 0.02,
        },
    );
    edges.offer(
        0,
        1,
        Edge {
            range_m: 1_000.0,
            tangent: 0.04,
        },
    );
    let behind = edges.loss_db([5_000.0, 10.0, 150.0]);
    let expected = edge_loss_db(1_000.0, 40.0, 5_000.0f64.hypot(10.0), 150.0);
    assert!(
        behind > 0.0 && (behind - expected).abs() < 1e-9,
        "{behind} vs {expected}"
    );
    assert_eq!(edges.loss_db([-5_000.0, -10.0, 150.0]), 0.0);
    assert_eq!(edges.loss_db([800.0, 1.0, 10.0]), 0.0);
    // High enough to clear the ridge's line of sight: no loss.
    assert_eq!(edges.loss_db([5_000.0, 10.0, 400.0]), 0.0);
}

#[test]
fn range_horizons_matches_sector_loss_to_the_bit_with_far_steepest_and_grazing() {
    let edge = |range_m, tangent| Edge { range_m, tangent };
    let (mut h, r, rm) = (Horizons::empty(), 286.967_040_482_605_6, 3_000.0);
    h.terrain.offer(0, 0, edge(r, 4.174_060_748_518_101 / r));
    h.terrain.offer(0, 4, edge(5_000.0, 0.02));
    h.buildings.offer(0, 0, edge(10.0, 0.02));
    // In-range edge in sector 1 with path difference ~6.225 m at ups[0] (above 6.0 m, below the
    // 18 dB clamp at ~6.3797 m), locking CAP_DELTA_M above the clamp.
    h.buildings.offer(1, 3, edge(100.0, 35.5 / 100.0));
    let (mut rh, mut gains) = (RangeHorizons::default(), [0.0; 24]);
    rh.prepare(&h, rm);
    let t = |d: f64| rm * d.to_radians().tan();
    let ups = [t(1.0 / 6.0), t(0.5), 43.636_308_282_983_21];
    let near_cap_loss = h.loss_toward_sector_db(1, rm, ups[0]);
    assert!(
        near_cap_loss > 17.5 && near_cap_loss < SCREENING_CAP_DB,
        "expected sub-cap loss near 6.2 m delta, got {near_cap_loss} dB"
    );
    let (n, mn, mx) = rh.bearing_gains(0, &ups.map(|u| (u, rm.hypot(u))), &mut gains);
    let mut want = Vec::new();
    for u in ups {
        for s in 0..8 {
            let l = h.loss_toward_sector_db(s, rm, u);
            if l > 0.0 {
                want.push(energy(-l));
            }
        }
    }
    assert!(!want.is_empty());
    let gb = gains[..n].iter().map(|g| g.to_bits());
    assert!(gb.eq(want.iter().map(|w| w.to_bits())));
    let wmn = want.iter().copied().fold(1.0, f64::min).to_bits();
    let wmx = want.iter().copied().fold(0.0, f64::max).to_bits();
    assert_eq!((mn.to_bits(), mx.to_bits()), (wmn, wmx));
}
