//! Tests for `tent`.

use super::*;

/// A row along a corridor takes it, also running the other way; one 150 m off, one across the
/// line, one beyond its end and one of the neighbouring country beside it do not; a network
/// line and a corridor together read corridor.
#[test]
fn rows_take_the_tier_of_their_countrys_line_they_run_on() {
    // At 50 N one ground metre is 1/cos(50 deg) = 1.556 Mercator metres.
    let y = crate::geodesy::WEB_MERCATOR_RADIUS_M
        * (std::f64::consts::FRAC_PI_4 + 25f64.to_radians())
            .tan()
            .ln();
    let k = 1.0 / 50f64.to_radians().cos();
    let text = format!(
        "2 DE 0 {y} {} {y}\n1 DE 0 {} {} {}\n",
        10_000.0 * k,
        y + 3_000.0 * k,
        10_000.0 * k,
        y + 3_000.0 * k
    );
    let network = FreightNetwork::parse(&text).unwrap();
    let row = |x0: f64, y0: f64, x1: f64, y1: f64| {
        network.tier(*b"DE", [x0 * k, y + y0 * k], [x1 * k, y + y1 * k])
    };
    assert_eq!(row(1_000.0, 50.0, 1_200.0, 50.0), Tier::Corridor);
    assert_eq!(row(1_200.0, -80.0, 1_000.0, -80.0), Tier::Corridor);
    assert_eq!(row(1_000.0, 150.0, 1_200.0, 150.0), Tier::Off);
    assert_eq!(row(1_000.0, -50.0, 1_000.0, 50.0), Tier::Off, "across");
    assert_eq!(
        row(10_300.0, 0.0, 10_500.0, 0.0),
        Tier::Off,
        "beyond the end"
    );
    assert_eq!(row(5_000.0, 3_020.0, 5_200.0, 3_020.0), Tier::Network);
    let swiss = network.tier(
        *b"CH",
        [1_000.0 * k, y + 50.0 * k],
        [1_200.0 * k, y + 50.0 * k],
    );
    assert_eq!(swiss, Tier::Off, "a neighbour's line");
    assert!(network.covers(*b"DE") && !network.covers(*b"CH"));
    let both = FreightNetwork::parse(&format!("1 DE 0 {y} 100 {y}\n2 DE 0 {y} 100 {y}\n")).unwrap();
    assert_eq!(both.tier(*b"DE", [20.0, y], [60.0, y]), Tier::Corridor);
    assert!(FreightNetwork::parse("3 DE 0 0 1 1\n").is_err());
    assert!(FreightNetwork::parse("1 DE 0 0 1\n").is_err());
    assert!(FreightNetwork::parse("1 0 0 1 1\n").is_err(), "no country");
}
