//! Tests for `turbines`.

use super::*;

/// A turbine stands at its hub with its rating's sound; an unknown hub stands at 105 m, a hub
/// tag error clamps to 175 m, a rating over 8 MW is unknown (the fleet's median sound).
#[test]
fn turbines_stand_at_their_hubs() {
    let turbines = Turbines::parse(
        "50.0\t14.0\t120\t3000\tuswtdb\n50.0001\t14.0\t0\t20000\tosm\n50.0002\t14.0\t250\t0\tosm\n",
    )
    .unwrap();
    let (gx, gy) = degrees_to_z30(50.0, 14.0);
    let mut out = Vec::new();
    assert_eq!(convert(&turbines, Square::of_z30(gx, gy), &mut out), 3);
    let heights: Vec<f64> = out.iter().map(|item| item.attribute.height_m).collect();
    assert_eq!(heights, vec![120.0, 105.0, 175.0]);
    let unknown = turbine_sound_power(None).band_levels_db();
    assert_eq!(out[1].attribute.emission, unknown);
    assert_ne!(out[0].attribute.emission, unknown);
    assert!(Turbines::parse("50\t14\t0\t0\n").is_err());
}
