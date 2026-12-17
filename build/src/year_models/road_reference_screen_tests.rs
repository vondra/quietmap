//! Tests for `road_reference_screen`.

use super::*;

/// Median 3 and deviations 2, 1, 0, 1, 97 (median 1): 3 +- 3 x 1.4826; an even count takes the
/// mean of its middle two.
#[test]
fn a_band_is_the_median_within_three_scaled_median_deviations() {
    let [low, high] = band(&[1.0, 2.0, 3.0, 4.0, 100.0]);
    assert!((low - (3.0 - 4.4478)).abs() < 1e-12 && (high - (3.0 + 4.4478)).abs() < 1e-12);
    let [low, high] = band(&[1.0, 2.0, 3.0, 4.0]);
    assert!((low - (2.5 - 4.4478)).abs() < 1e-12 && (high - (2.5 + 4.4478)).abs() < 1e-12);
    assert!(band(&[]).iter().all(|b| b.is_nan()));
}

/// One pair of `highway` in `subdivision`: `k` times the model's 1,000 vehicle-km a day,
/// `km` mapped over `sections` control sections, 70 % light vehicles.
fn pair(
    tables: &mut (BTreeMap<Pair, Counted>, BTreeMap<Pair, Mapped>),
    (highway, subdivision): Pair,
    (k, km, sections): (f64, f64, usize),
) {
    let total = 365.0 * 1_000.0 * k;
    tables.0.insert(
        (highway, subdivision),
        Counted {
            vehicle_km: [0.7, 0.1, 0.1, 0.1].map(|share| share * total),
            sections,
        },
    );
    tables.1.insert(
        (highway, subdivision),
        Mapped {
            km,
            expected_vehicle_km: 1_000.0,
        },
    );
}

/// Ten highways: five of one province whose k (e^-0.4 .. e^0.4) and km per section (8 .. 12)
/// spread the bands, 6 with k = e^3, 7 with 1,000 km a section, and three of several
/// provinces. k's deviations have the median 0.1 (band e^+-0.445), km per section's 0.100
/// about ln 10 (band 6.40 - 15.6): 6 and 7 keep no row. Among the provinces of 8, 9 and 10
/// the median deviation is ln 1.1 (both bands e^+-0.424): 9's province of 1 km for a section
/// (7.75 the highway's) and 10's of 1.75 times its highway's k keep their estimates.
#[test]
fn outlying_highways_and_provinces_keep_their_estimates() {
    let mut tables = (BTreeMap::new(), BTreeMap::new());
    for (highway, (log_k, km)) in [
        (-0.4, 8.0),
        (-0.2, 9.0),
        (0.0, 10.0),
        (0.2, 11.0),
        (0.4, 12.0),
    ]
    .into_iter()
    .enumerate()
    {
        pair(
            &mut tables,
            (highway as u16 + 1, 10),
            (f64::exp(log_k), km, 1),
        );
    }
    pair(&mut tables, (6, 10), (3f64.exp(), 10.0, 1));
    pair(&mut tables, (7, 10), (1.0, 1_000.0, 1));
    for (province, (k, km)) in [(10, (0.9, 9.0)), (11, (1.0, 10.0)), (12, (1.1, 11.0))] {
        pair(&mut tables, (8, province), (k, km, 1));
    }
    for (province, km) in [(10, 10.0), (11, 10.0), (12, 10.0), (13, 1.0)] {
        pair(&mut tables, (9, province), (1.0, km, 1));
    }
    for (province, k) in [(10, 0.75), (11, 0.75), (12, 0.75), (13, 1.75)] {
        pair(&mut tables, (10, province), (k, 10.0, 1));
    }
    // A section without mapped rows and one without traffic count for nothing.
    tables.0.insert((11, 10), tables.0[&(3, 10)]);
    pair(&mut tables, (12, 10), (0.0, 10.0, 1));
    let (rows, record) = screen(&tables.0, &tables.1);
    let kept: Vec<Pair> = rows.iter().map(|(pair, _, _)| *pair).collect();
    let mut expected: Vec<Pair> = (1..=5).map(|h| (h, 10)).collect();
    expected.extend([(8, 10), (8, 11), (8, 12), (9, 10), (9, 11), (9, 12)]);
    expected.extend([(10, 10), (10, 11), (10, 12)]);
    assert_eq!(kept, expected);
    let (_, daily, shares) = rows.iter().find(|(pair, _, _)| *pair == (3, 10)).unwrap();
    assert!((daily - 100.0).abs() < 1e-9);
    assert!(
        shares
            .iter()
            .zip([0.7, 0.1, 0.1, 0.1])
            .all(|(a, b)| (a - b).abs() < 1e-12)
    );
    let bounds = |name: &str| -> Vec<f64> {
        record["bands"][name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    };
    let k: f64 = 3.0 * 1.4826 * 0.1;
    assert!(
        (bounds("k")[0] - (-k).exp()).abs() < 1e-12 && (bounds("k")[1] - k.exp()).abs() < 1e-12
    );
    let section = 3.0 * 1.4826 * 0.5 * (1.1f64.ln() + (10.0f64 / 9.0).ln());
    assert!((bounds("highway_km_per_section")[1] - 10.0 * section.exp()).abs() < 1e-9);
    let province = 3.0 * 1.4826 * 1.1f64.ln();
    assert!((bounds("k_ratio")[1] - province.exp()).abs() < 1e-12);
    assert!((bounds("km_per_section_ratio")[0] - (-province).exp()).abs() < 1e-12);
    assert_eq!(record["highways"], 10);
}
