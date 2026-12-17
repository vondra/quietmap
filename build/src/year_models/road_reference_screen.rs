//! Screen a highway department's per-province counts against the mapped roads by 3-MAD rules.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// A screening band is the median within this many scaled median absolute deviations.
const OUTLIER_DEVIATIONS: f64 = 3.0;
/// The median absolute deviation's scale to a normal distribution's standard deviation.
const MAD_TO_SIGMA: f64 = 1.4826;

/// A highway number and the subdivision its rows lie in.
pub(crate) type Pair = (u16, u8);

/// A numbered road's mapped length and the major-road model's expected vehicle-km a day there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Mapped {
    /// Cross-section km: a one-way carriageway counts half the road.
    pub km: f64,
    /// The carriageways' own expected traffic along their whole length.
    pub expected_vehicle_km: f64,
}

/// One pair's department record: vehicle-km a year (light, medium, heavy, motorcycles) and the
/// control sections behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Counted {
    pub vehicle_km: [f64; 4],
    pub sections: usize,
}

/// The median as the 2026 screening took it: the mean of the middle two of an even count; none
/// of no values (a band that admits nothing).
fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n == 0 {
        f64::NAN
    } else if n % 2 == 1 {
        values[n / 2]
    } else {
        0.5 * (values[n / 2 - 1] + values[n / 2])
    }
}

/// The bounds of a value's 3-MAD band among `values`.
pub(crate) fn band(values: &[f64]) -> [f64; 2] {
    let centre = median(&mut values.to_vec());
    let spread = MAD_TO_SIGMA
        * median(
            &mut values
                .iter()
                .map(|v| (v - centre).abs())
                .collect::<Vec<_>>(),
        );
    [
        centre - OUTLIER_DEVIATIONS * spread,
        centre + OUTLIER_DEVIATIONS * spread,
    ]
}

fn within([low, high]: [f64; 2], value: f64) -> bool {
    (low..=high).contains(&value)
}

/// The kept highway-subdivision pairs with their daily traffic and shares, and the screening's
/// record. A highway is kept when its vehicle-km over the model's expectation and its mapped km
/// per control section lie in the country's 3-MAD bands; a subdivision of a highway of several
/// when its km per section and its ratio to the expectation, each against its highway's, lie in
/// the bands of all such subdivisions.
pub(crate) fn screen(
    counted: &BTreeMap<Pair, Counted>,
    mapped: &BTreeMap<Pair, Mapped>,
) -> (Vec<(Pair, f64, [f64; 4])>, Value) {
    let mut highways: BTreeMap<u16, (Counted, Mapped, Vec<Pair>)> = BTreeMap::new();
    for (&pair, record) in counted {
        let Some(map) = mapped.get(&pair).filter(|m| m.km > 0.0) else {
            continue;
        };
        if record.vehicle_km.iter().sum::<f64>() <= 0.0 {
            continue;
        }
        let entry = highways.entry(pair.0).or_default();
        for (sum, value) in entry.0.vehicle_km.iter_mut().zip(record.vehicle_km) {
            *sum += value;
        }
        entry.0.sections += record.sections;
        entry.1.km += map.km;
        entry.1.expected_vehicle_km += map.expected_vehicle_km;
        entry.2.push(pair);
    }
    let total = |c: &Counted| c.vehicle_km.iter().sum::<f64>();
    let log_k = |c: &Counted, m: &Mapped| (total(c) / 365.0 / m.expected_vehicle_km).ln();
    let log_km_per_section = |c: &Counted, m: &Mapped| (m.km / c.sections as f64).ln();
    let k_band = band(
        &highways
            .values()
            .map(|(c, m, _)| log_k(c, m))
            .collect::<Vec<_>>(),
    );
    let section_band = band(
        &highways
            .values()
            .map(|(c, m, _)| log_km_per_section(c, m))
            .collect::<Vec<_>>(),
    );
    let kept: BTreeSet<u16> = highways
        .iter()
        .filter(|(_, (c, m, _))| {
            within(k_band, log_k(c, m)) && within(section_band, log_km_per_section(c, m))
        })
        .map(|(h, _)| *h)
        .collect();
    let relative = |pair: &Pair| {
        let (hc, hm, _) = &highways[&pair.0];
        let (c, m) = (&counted[pair], &mapped[pair]);
        (
            log_km_per_section(c, m) - log_km_per_section(hc, hm),
            (total(c) / m.expected_vehicle_km).ln() - (total(hc) / hm.expected_vehicle_km).ln(),
        )
    };
    let shared: Vec<Pair> = kept
        .iter()
        .flat_map(|h| &highways[h].2)
        .filter(|p| highways[&p.0].2.len() > 1)
        .copied()
        .collect();
    let relatives: Vec<(f64, f64)> = shared.iter().map(relative).collect();
    let length_band = band(&relatives.iter().map(|r| r.0).collect::<Vec<_>>());
    let ratio_band = band(&relatives.iter().map(|r| r.1).collect::<Vec<_>>());
    let mut rows = Vec::new();
    let mut dropped = Vec::new();
    for (&number, (c, m, pairs)) in &highways {
        if !kept.contains(&number) {
            dropped.push(json!({"number": number, "k": log_k(c, m).exp(), "km": m.km, "sections": c.sections}));
            continue;
        }
        for pair in pairs {
            let (length, ratio) = relative(pair);
            if pairs.len() > 1 && !(within(length_band, length) && within(ratio_band, ratio)) {
                dropped.push(json!({"number": pair.0, "subdivision": pair.1, "km_per_section_ratio": length.exp(), "k_ratio": ratio.exp()}));
                continue;
            }
            let (record, map) = (&counted[pair], &mapped[pair]);
            let sum = total(record);
            rows.push((
                *pair,
                sum / 365.0 / map.km,
                record.vehicle_km.map(|v| v / sum),
            ));
        }
    }
    let exp = |[low, high]: [f64; 2]| [low.exp(), high.exp()];
    let record = json!({
        "bands": {"k": exp(k_band), "highway_km_per_section": exp(section_band), "km_per_section_ratio": exp(length_band), "k_ratio": exp(ratio_band)},
        "highways": highways.len(), "kept_highways": kept.len(), "pairs": rows.len(),
        "km_kept": rows.iter().map(|(p, _, _)| mapped[p].km).sum::<f64>(),
        "km_numbered": mapped.iter().filter(|((h, _), _)| highways.contains_key(h)).map(|(_, m)| m.km).sum::<f64>(),
        "dropped": dropped,
    });
    (rows, record)
}

#[cfg(test)]
#[path = "road_reference_screen_tests.rs"]
mod tests;
