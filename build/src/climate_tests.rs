//! Tests for `climate`.

use super::*;

/// Prague (9.3, 18.2, 0.6 C) heats 2,640 K days and hardly cools; Bangkok (28.5, 29.9, 26.8)
/// cools 3,830 and never heats; Oslo (5.8, 15.5, -3.2) heats 3,730.
#[test]
fn degree_days_follow_the_quarters() {
    let place = |mean: f64, warm: f64, cold: f64| {
        let amplitude = (warm - cold) / (2.0 * QUARTER_MEAN_OF_AMPLITUDE);
        let above = |base: f64| 365.0 * mean_excess(mean, amplitude, base);
        (
            above(HEATING_BASE_C) - 365.0 * (mean - HEATING_BASE_C),
            above(COOLING_BASE_C),
        )
    };
    let (heating, cooling) = place(9.3, 18.2, 0.6);
    assert!(
        (heating - 2_640.0).abs() < 15.0 && cooling < 50.0,
        "{heating} {cooling}"
    );
    let (heating, cooling) = place(28.5, 29.9, 26.8);
    assert!(
        heating == 0.0 && (cooling - 3_832.5).abs() < 1.0,
        "{heating} {cooling}"
    );
    let (heating, cooling) = place(5.8, 15.5, -3.2);
    assert!(
        (heating - 3_727.0).abs() < 15.0 && cooling == 0.0,
        "{heating} {cooling}"
    );
}

/// Paris (12.4, 19.5, 5.5 C) reaches 12.5 C half the year, Barcelona (16.5, 23.5, 10.5) seven
/// tenths of it, Bangkok always, Tromsø never.
#[test]
fn shares_of_the_year_follow_the_quarters() {
    let share = |mean: f64, warm: f64, cold: f64| {
        share_above(
            mean,
            (warm - cold) / (2.0 * QUARTER_MEAN_OF_AMPLITUDE),
            12.5,
        )
    };
    assert!((share(12.4, 19.5, 5.5) - 0.50).abs() < 0.01);
    assert!((share(16.5, 23.5, 10.5) - 0.69).abs() < 0.01);
    assert_eq!(share(28.5, 30.0, 27.0), 1.0);
    assert_eq!(share(3.0, 10.0, -3.0), 0.0);
}

/// Bilinear between cell centres, the mean of the land corners on a coast, 20 C at sea.
#[test]
fn the_grid_reads_between_cell_centres_and_skips_the_sea() {
    let mut cells = vec![-3.4e38f32; COLUMNS * ROWS];
    let (row, column) = (240, 1_164);
    for (dr, dc, value) in [(0, 0, 9.0), (0, 1, 11.0), (1, 0, 9.0), (1, 1, 11.0)] {
        cells[(row + dr) * COLUMNS + column + dc] = value;
    }
    let grid = Temperature { cells };
    let centre = |r: usize, c: usize| {
        (
            90.0 - (r as f64 + 0.5) / 6.0,
            -180.0 + (c as f64 + 0.5) / 6.0,
        )
    };
    let (lat, lon) = centre(row, column);
    assert!((grid.at(lat, lon) - 9.0).abs() < 1e-6);
    assert!((grid.at(lat, lon + 1.0 / 12.0) - 10.0).abs() < 1e-6);
    let (_, east) = centre(row, column + 1);
    assert!(
        (grid.at(lat, east + 1.0 / 12.0) - 11.0).abs() < 1e-6,
        "coast"
    );
    assert_eq!(grid.at(0.0, -30.0), REFERENCE_AIR_TEMPERATURE_C);
    // An island two cells off the coast takes the coast's land; the open sea none.
    let (island_lat, _) = centre(row, column);
    let (_, island_lon) = centre(row, column + 3);
    assert_eq!(grid.on_land(island_lat, island_lon), Some(11.0));
    assert_eq!(grid.on_land(0.0, -30.0), None);
}
