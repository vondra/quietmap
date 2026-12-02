//! Unit tests for building standalone row and part loudness (`alone`).

use super::*;
use crate::distribution::Distribution;
use crate::loudness::{LayerSound, Loudness, NO_FLIGHTS, curves};
use crate::percentiles::tests::contributor;
use physics::bands::{BANDS, energy};
use serde_json::json;

fn road_curves(level_db: f64) -> [crate::loudness::Curve; PERIODS] {
    let shape: [f64; BANDS] = [0.002, 0.03, 0.09, 0.28, 0.42, 0.18, 0.03, 0.004];
    let layer_sound = LayerSound {
        layer: Layer::Road,
        energy: [energy(level_db); PERIODS],
        spectrum: [shape; PERIODS],
    };
    curves(&[layer_sound], &NO_FLIGHTS)
}

fn empty_curves() -> [crate::loudness::Curve; PERIODS] {
    let layer_sound = LayerSound {
        layer: Layer::Road,
        energy: [0.0; PERIODS],
        spectrum: [[0.0; BANDS]; PERIODS],
    };
    curves(&[layer_sound], &NO_FLIGHTS)
}

fn wall_with(
    rx: usize,
    layer_curves: Vec<(Layer, [crate::loudness::Curve; PERIODS])>,
    contributors: BTreeMap<u64, Contributor>,
) -> WallFinal {
    WallFinal {
        rx,
        loudness: Loudness {
            mean_sone: [1.0; PERIODS],
            nden_sone: 1.0,
        },
        distributions: std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db)),
        layer_ndens: [None; 6],
        layer_curves,
        group_shares: BTreeMap::new(),
        contributors,
        aircraft_share: 0.0,
        rest_share: 0.0,
        energy: [0.0; PERIODS],
    }
}

fn pilot_with(contributors: BTreeMap<u64, Contributor>) -> WallPilot {
    WallPilot {
        total_nden: 1.0,
        mean_sone: [1.0; PERIODS],
        distributions: std::array::from_fn(|_| {
            Distribution::empty(crate::place::pilot::PILOT_RESOLUTION.bin_db)
        }),
        layer_nden: [0.0; 6],
        group_amount: BTreeMap::new(),
        contributors,
        aircraft_amount: 0.0,
        rest_amount: 0.0,
        lden_energy: 0.0,
    }
}

/// Single-part building rows must use `own_nden` directly (matching exact reference and
/// Single-point clicks) instead of a binned distribution.
#[test]
fn exact_single_part_alone_sone_matches_own_nden() {
    let rc = road_curves(60.0);
    let part = contributor(7, Layer::Road, 58.0, 10.0);
    let display = json!({"name": "Quiet Lane", "speed_kmh": 50.0, "aadt_light": 40.0});
    let passes = Passes::read(Layer::Road, &display);
    let line = Line::of(&part.group(), &passes).expect("intermittent road has a moving line");
    let expected = own_nden(Some(&line), [0.0; PERIODS], &rc);

    let wall = wall_with(
        0,
        vec![(Layer::Road, rc)],
        BTreeMap::from([(7, part.clone())]),
    );
    let mut rows = vec![Row::of(part)];
    let displays = HashMap::from([(7, display)]);
    let weights = HashMap::from([(0, 1.0)]);
    score_building_rows(&mut rows, &displays, &[wall], &weights, &[], &[], &[1.0]);
    let got = rows[0].nden_sone.unwrap();
    assert!(
        (got - expected).abs() < 1e-12,
        "single-part alone sone must equal own_nden ({expected}), got {got}"
    );
}

/// Drives `score_building_rows` on a stratified building with:
/// 1. completed != pilot on BOTH sides of the old ratio-4 threshold (`pilot_all / pilot_strat < 4`
///    and `> 4`), verifying one additive paired-difference formula everywhere (never multiplicative
///    ratio below 4 or a jump above 4), and
/// 2. a pilot-only row heard ONLY on unselected walls while `walls[0]` has an empty layer
///    spectrum, verifying a positive Alone value (never 0 sone).
#[test]
fn score_building_rows_cancels_skew_and_scores_unselected_pilot_rows() {
    let rc = road_curves(65.0);
    let steady_display = json!({"name": "Steady Ave"});
    let side_display = json!({"name": "Side St"});
    let quiet_display = json!({"name": "Back Alley", "speed_kmh": 30.0, "aadt_light": 80.0});
    let quiet_passes = Passes::read(Layer::Road, &quiet_display);

    // Row 10 (`pilot_all / pilot_strat < 4`): picked wall 0 has pilot 54 dB vs completed 60 dB
    // (`full_strat != pilot_strat`); unpicked walls 1..3 have pilot 62 dB.
    let low_pilot_0 = contributor(10, Layer::Road, 54.0, 20.0);
    let low_full_0 = contributor(10, Layer::Road, 60.0, 20.0);
    let low_pilot_rest = contributor(10, Layer::Road, 62.0, 15.0);
    let mean_low = contributor(10, Layer::Road, 61.0, 15.0);

    // Row 11 (`pilot_all / pilot_strat > 4`): picked wall 0 has pilot 42 dB vs completed 50 dB
    // (`full_strat != pilot_strat`); unpicked walls 1..3 have pilot 70 dB.
    let hi_pilot_0 = contributor(11, Layer::Road, 42.0, 30.0);
    let hi_full_0 = contributor(11, Layer::Road, 50.0, 30.0);
    let hi_pilot_rest = contributor(11, Layer::Road, 70.0, 10.0);
    let mean_hi = contributor(11, Layer::Road, 68.8, 10.0);

    // Row 20 (pilot-only on unpicked walls 1..3).
    let back_c = contributor(20, Layer::Road, 58.0, 12.0);
    let back_line = Line::of(&back_c.group(), &quiet_passes);
    let exact_back = 0.75 * own_nden(back_line.as_ref(), [0.0; PERIODS], &rc);

    let low_ps = own_nden(None, low_pilot_0.energy, &rc);
    let low_fs = own_nden(None, low_full_0.energy, &rc);
    let low_pa = 0.25 * low_ps + 0.75 * own_nden(None, low_pilot_rest.energy, &rc);
    let low_ratio = low_pa / low_ps;
    assert!(
        low_ratio > 1.2 && low_ratio < 4.0,
        "row 10 must sit below the old ratio 4 threshold, got {low_ratio:.2}"
    );
    assert!(
        (low_fs - low_ps).abs() > 0.5,
        "row 10 completed and pilot loudness must differ"
    );
    let expected_low = low_pa + (low_fs - low_ps);
    let old_mult_low = low_fs * low_ratio;
    assert!(
        (expected_low - old_mult_low).abs() > 0.3,
        "additive paired difference ({expected_low:.3}) must differ from old ratio estimator ({old_mult_low:.3})"
    );

    let hi_ps = own_nden(None, hi_pilot_0.energy, &rc);
    let hi_fs = own_nden(None, hi_full_0.energy, &rc);
    let hi_pa = 0.25 * hi_ps + 0.75 * own_nden(None, hi_pilot_rest.energy, &rc);
    let hi_ratio = hi_pa / hi_ps;
    assert!(
        hi_ratio > 4.0,
        "row 11 must cross the old ratio > 4 threshold, got {hi_ratio:.2}"
    );
    assert!(
        (hi_fs - hi_ps).abs() > 0.2,
        "row 11 completed and pilot loudness must differ"
    );
    let expected_hi = hi_pa + (hi_fs - hi_ps);

    let picked_wall = wall_with(
        0,
        vec![(Layer::Road, road_curves(65.0))],
        BTreeMap::from([(10, low_full_0), (11, hi_full_0)]),
    );
    let pilots = vec![
        pilot_with(BTreeMap::from([(10, low_pilot_0), (11, hi_pilot_0)])),
        pilot_with(BTreeMap::from([
            (10, low_pilot_rest.clone()),
            (11, hi_pilot_rest.clone()),
            (20, back_c.clone()),
        ])),
        pilot_with(BTreeMap::from([
            (10, low_pilot_rest.clone()),
            (11, hi_pilot_rest.clone()),
            (20, back_c.clone()),
        ])),
        pilot_with(BTreeMap::from([
            (10, low_pilot_rest),
            (11, hi_pilot_rest),
            (20, back_c.clone()),
        ])),
    ];
    let mut rows = vec![Row::of(mean_low), Row::of(mean_hi)];
    let displays = HashMap::from([
        (10, steady_display),
        (11, side_display),
        (20, quiet_display),
    ]);
    let wall_weights = HashMap::from([(0, 1.0)]);
    let place_weights = [0.25; 4];
    score_building_rows(
        &mut rows,
        &displays,
        &[picked_wall],
        &wall_weights,
        &pilots,
        &[(Layer::Road, road_curves(65.0))],
        &place_weights,
    );
    let got_low = rows[0].nden_sone.unwrap();
    let got_hi = rows[1].nden_sone.unwrap();
    assert!(
        (got_low - expected_low).abs() < 1e-6,
        "ratio < 4 row must use paired difference ({expected_low:.6}), got {got_low:.6}"
    );
    assert!(
        (got_hi - expected_hi).abs() < 1e-6,
        "ratio > 4 row must use paired difference ({expected_hi:.6}), got {got_hi:.6}"
    );

    // Pilot-only row 20 when wall 0 has empty Road curve (0 sone on old `!matched_wall` branch).
    let silent_wall = wall_with(0, vec![(Layer::Road, empty_curves())], BTreeMap::new());
    let mut back_rows = vec![Row::of(back_c)];
    score_building_rows(
        &mut back_rows,
        &displays,
        &[silent_wall],
        &wall_weights,
        &pilots,
        &[(Layer::Road, road_curves(65.0))],
        &place_weights,
    );
    let got_back = back_rows[0].nden_sone.unwrap();
    assert!(
        got_back > 0.5 && (got_back - exact_back).abs() < 0.05 * exact_back,
        "unselected pilot-only row must keep positive Alone near {exact_back:.3}, got {got_back:.3}"
    );
}

/// A multi-part row combining one day-only part and one night-only part (each 1 sone alone)
/// Must add linearly across disjoint periods to 2 sone on pilot walls rather than power-summing
/// Scalar Nden to ~1.23 sone.
#[test]
fn multi_part_day_only_and_night_only_parts_add_linearly_on_pilot() {
    let rc = road_curves(60.0);
    // Binary-search steady levels so part 1 (day only) and part 2 (night only) each score
    // 1.0 sone standalone on `rc`.
    let solve_level = |period: usize| -> f64 {
        let (mut lo, mut hi) = (20.0f64, 90.0f64);
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            let mut e = [0.0; PERIODS];
            e[period] = energy(mid);
            if own_nden(None, e, &rc) < 1.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    };
    let mut day_part = contributor(30, Layer::Road, 50.0, 15.0);
    day_part.energy = [energy(solve_level(0)), 0.0, 0.0];
    let mut night_part = contributor(31, Layer::Road, 50.0, 15.0);
    night_part.energy = [0.0, 0.0, energy(solve_level(2))];
    assert!((own_nden(None, day_part.energy, &rc) - 1.0).abs() < 1e-6);
    assert!((own_nden(None, night_part.energy, &rc) - 1.0).abs() < 1e-6);

    let mut row = Row::of(day_part.clone());
    row.parts.push(night_part.clone());
    let mut rows = vec![row];
    let displays = HashMap::from([
        (30, json!({"name": "Day/Night Road"})),
        (31, json!({"name": "Day/Night Road"})),
    ]);
    // Picked wall 0 does not hear this row; unpicked walls 1..3 hear both parts, so the
    // multi-part pilot combination determines `row.nden_sone` directly.
    let silent_wall = wall_with(0, vec![(Layer::Road, road_curves(60.0))], BTreeMap::new());
    let heard = BTreeMap::from([(30, day_part), (31, night_part)]);
    let pilots = vec![
        pilot_with(BTreeMap::new()),
        pilot_with(heard.clone()),
        pilot_with(heard.clone()),
        pilot_with(heard),
    ];
    let wall_weights = HashMap::from([(0, 1.0)]);
    let place_weights = [0.25; 4];
    score_building_rows(
        &mut rows,
        &displays,
        &[silent_wall],
        &wall_weights,
        &pilots,
        &[(Layer::Road, road_curves(60.0))],
        &place_weights,
    );
    // 0.75 of walls hear 1.0 (day) + 1.0 (night) = 2.0 sone jointly -> building mean 1.50 sone
    // (old scalar power-sum gave 0.75 * 2^(1/log2(10)) ~= 0.925 sone).
    let got_row = rows[0].nden_sone.unwrap();
    assert!(
        (got_row - 1.5).abs() < 1e-5,
        "day-only + night-only parts must add linearly to 1.50 sone (2.0 per heard wall), got {got_row:.6}"
    );
    assert!((rows[0].parts[0].nden_sone.unwrap() - 0.75).abs() < 1e-5);
    assert!((rows[0].parts[1].nden_sone.unwrap() - 0.75).abs() < 1e-5);
}

/// A multi-part railway row where only one part reaches a wall, with positive
/// Energy (40 dB), a displayed speed, and zero/missing train counts (zero pass rate), must hold
/// Its mean as steady loudness just like `distributions_of` rather than returning 0 sone.
#[test]
fn multi_part_row_with_single_zero_rate_railway_part_keeps_steady_loudness() {
    let rc = road_curves(40.0);
    let part_a = contributor(40, Layer::Railway, 40.0, 20.0);
    let part_b = contributor(41, Layer::Railway, 40.0, 20.0);
    let mut row = Row::of(part_a.clone());
    row.parts.push(part_b);
    let mut rows = vec![row];
    let displays = HashMap::from([
        (40, json!({"name": "Line A", "speed_kmh": 80})),
        (41, json!({"name": "Line A", "speed_kmh": 80})),
    ]);
    let passes = Passes::read(Layer::Railway, &displays[&40]);
    let line = Line::of(&part_a.group(), &passes).expect("railway speed produces a Line");
    let expected = loudness(
        &distributions_of(&[line], [0.0; PERIODS], Resolution::CLICK),
        &rc,
    )
    .nden_sone;
    assert!(expected > 0.5, "steady 40 dB must be audible: {expected}");

    let wall = wall_with(
        0,
        vec![(Layer::Railway, road_curves(40.0))],
        BTreeMap::from([(40, part_a)]),
    );
    let wall_weights = HashMap::from([(0, 1.0)]);
    score_building_rows(
        &mut rows,
        &displays,
        &[wall],
        &wall_weights,
        &[],
        &[],
        &[1.0],
    );
    let got = rows[0].nden_sone.unwrap();
    assert!(
        (got - expected).abs() < 1e-9,
        "single active zero-rate railway part in multi-part row must match distributions_of ({expected:.6} sone), got {got:.6}"
    );

    // Two weather states landing inside one 0.5 dB CLICK bin must also match `distributions_of`
    // (converting the CLICK bin mean) rather than converting each weather state separately.
    let mut weather_part = contributor(42, Layer::Road, 50.0, 20.0);
    let (calm, fav) = (energy(49.8), energy(50.2));
    let mean = 0.5 * (calm + fav);
    weather_part.energy = [mean; PERIODS];
    weather_part.weather = crate::percentiles::Weather::default();
    weather_part
        .weather
        .add(&[mean; PERIODS], &[[calm; PERIODS], [fav; PERIODS]]);
    let weather_b = contributor(43, Layer::Road, 50.0, 20.0);
    let mut w_row = Row::of(weather_part.clone());
    w_row.parts.push(weather_b);
    let mut w_rows = vec![w_row];
    let w_displays = HashMap::from([
        (
            42,
            json!({"name": "Weather Road", "aadt_light": 50000, "speed_kmh": 50}),
        ),
        (
            43,
            json!({"name": "Weather Road", "aadt_light": 50000, "speed_kmh": 50}),
        ),
    ]);
    let w_line = Line::of(
        &weather_part.group(),
        &Passes::read(Layer::Road, &w_displays[&42]),
    )
    .expect("weather spread produces a Line");
    let w_expected = loudness(
        &distributions_of(&[w_line], [0.0; PERIODS], Resolution::CLICK),
        &road_curves(50.0),
    )
    .nden_sone;
    let w_wall = wall_with(
        0,
        vec![(Layer::Road, road_curves(50.0))],
        BTreeMap::from([(42, weather_part)]),
    );
    score_building_rows(
        &mut w_rows,
        &w_displays,
        &[w_wall],
        &wall_weights,
        &[],
        &[],
        &[1.0],
    );
    assert_eq!(w_rows[0].nden_sone.unwrap().to_bits(), w_expected.to_bits());
}

/// A single-part zero-rate railway row (40 dB, speed 80 km/h, no train count), an individual
/// zero-rate part of a multi-part row, and the stratified pilot proxy (`OwnShape`) must all hold
/// the line at its mean loudness (~4.641036 sone) rather than returning 0 sone.
#[test]
fn single_part_and_pilot_zero_rate_railway_hold_mean_loudness() {
    let rc = road_curves(40.0);
    let part_a = contributor(40, Layer::Railway, 40.0, 20.0);
    let part_b = contributor(41, Layer::Railway, 40.0, 20.0);
    let displays = HashMap::from([
        (40, json!({"name": "Line A", "speed_kmh": 80})),
        (41, json!({"name": "Line A", "speed_kmh": 80})),
    ]);
    let passes = Passes::read(Layer::Railway, &displays[&40]);
    let line = Line::of(&part_a.group(), &passes).expect("railway speed produces a Line");
    let expected = loudness(
        &distributions_of(&[line], [0.0; PERIODS], Resolution::CLICK),
        &rc,
    )
    .nden_sone;
    assert!(
        expected > 4.0,
        "40 dB steady must be ~4.64 sone: {expected}"
    );

    let wall_weights = HashMap::from([(0, 1.0)]);

    // 1. Single-part row on a completed wall (exact/census path).
    let wall_single = wall_with(
        0,
        vec![(Layer::Railway, road_curves(40.0))],
        BTreeMap::from([(40, part_a.clone())]),
    );
    let mut single_rows = vec![Row::of(part_a.clone())];
    score_building_rows(
        &mut single_rows,
        &displays,
        &[wall_single],
        &wall_weights,
        &[],
        &[],
        &[1.0],
    );
    let got_single_row = single_rows[0].nden_sone.unwrap();
    let got_single_part = single_rows[0].parts[0].nden_sone.unwrap();
    assert!(
        (got_single_row - expected).abs() < 1e-9 && (got_single_part - expected).abs() < 1e-9,
        "single-part zero-rate railway must hold mean ({expected:.6} sone), got row={got_single_row:.6} part={got_single_part:.6}"
    );

    // 2. Individual active part of a multi-part row must match its combined row.
    let mut multi_row = Row::of(part_a.clone());
    multi_row.parts.push(part_b);
    let mut multi_rows = vec![multi_row];
    let wall_multi = wall_with(
        0,
        vec![(Layer::Railway, road_curves(40.0))],
        BTreeMap::from([(40, part_a.clone())]),
    );
    score_building_rows(
        &mut multi_rows,
        &displays,
        &[wall_multi],
        &wall_weights,
        &[],
        &[],
        &[1.0],
    );
    let got_multi_part = multi_rows[0].parts[0].nden_sone.unwrap();
    assert!(
        (got_multi_part - expected).abs() < 1e-9,
        "zero-rate railway part inside multi-part row must hold mean ({expected:.6} sone), got {got_multi_part:.6}"
    );

    // 3. Stratified pilot proxy on unpicked walls (3 of 4 walls hear part_a, picked wall 0 does not).
    let silent_wall = wall_with(0, vec![(Layer::Railway, empty_curves())], BTreeMap::new());
    let heard = BTreeMap::from([(40, part_a.clone())]);
    let pilots = vec![
        pilot_with(BTreeMap::new()),
        pilot_with(heard.clone()),
        pilot_with(heard.clone()),
        pilot_with(heard),
    ];
    let mut pilot_rows = vec![Row::of(part_a)];
    score_building_rows(
        &mut pilot_rows,
        &displays,
        &[silent_wall],
        &wall_weights,
        &pilots,
        &[(Layer::Railway, road_curves(40.0))],
        &[0.25; 4],
    );
    let expected_pilot = 0.75 * expected;
    let got_pilot_row = pilot_rows[0].nden_sone.unwrap();
    let got_pilot_part = pilot_rows[0].parts[0].nden_sone.unwrap();
    assert!(
        (got_pilot_row - expected_pilot).abs() < 1e-6
            && (got_pilot_part - expected_pilot).abs() < 1e-6,
        "pilot zero-rate railway must hold mean ({expected_pilot:.6} sone), got row={got_pilot_row:.6} part={got_pilot_part:.6}"
    );
}
