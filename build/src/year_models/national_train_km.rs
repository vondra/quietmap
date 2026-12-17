//! A country's published train-km a day by train type, from Eurostat's train movements table.
use anyhow::{Context, Result, anyhow, ensure};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// A country's published train-km a day by train type: (year, passenger), (year, goods), and the
/// passenger figure's own error from its series.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct NationalTrainKm {
    pub passenger: Option<(i32, f64)>,
    pub freight: Option<(i32, f64)>,
    pub passenger_error: Option<PassengerError>,
}

/// Years whose train-km the pandemic moved: a change from or to one tells nothing of a figure's
/// error.
const PANDEMIC_YEARS: std::ops::RangeInclusive<i32> = 2020..=2022;

/// A national passenger figure's own error, from its Eurostat series: the median absolute
/// year-on-year change over its last four reported changes neither end of which falls in the
/// pandemic years (`changes`, newest first, up to the figure's `year`), times one plus the
/// figure's `age` in years before the map's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(super) struct PassengerError {
    pub error: f64,
    pub year: i32,
    pub age: i32,
    pub changes: [f64; 4],
}

/// A passenger figure's own error from its series of thousand train-km by year up to the figure's
/// `year` ([`PassengerError`]): none where the series gives fewer than four such changes.
fn passenger_error(
    series: &BTreeMap<i32, f64>,
    year: i32,
    map_year: i32,
) -> Option<PassengerError> {
    let changes: Vec<f64> = series
        .range(..=year)
        .rev()
        .filter(|&(&year, _)| {
            !PANDEMIC_YEARS.contains(&year) && !PANDEMIC_YEARS.contains(&(year - 1))
        })
        .filter_map(|(&year, &value)| {
            let previous = *series.get(&(year - 1))?;
            (previous > 0.0).then(|| (value / previous - 1.0).abs())
        })
        .take(4)
        .collect();
    let changes: [f64; 4] = changes.try_into().ok()?;
    let mut sorted = changes;
    sorted.sort_by(f64::total_cmp);
    let median = 0.5 * (sorted[1] + sorted[2]);
    let age = (map_year - year).max(0);
    Some(PassengerError {
        error: median * f64::from(1 + age),
        year,
        age,
        changes,
    })
}

/// Eurostat's national train-km (JSON-stat 2.0, thousand train-km by train type, country and year)
/// a day: for each country and type, the latest year within `years`, and the passenger figure's
/// own error from all its series up to that year, against the map's year. Eurostat writes Greece
/// EL and the United Kingdom UK; its aggregates (EU27_2020 ...) are not countries.
pub(super) fn from_eurostat(
    dataset: &Value,
    years: std::ops::RangeInclusive<i32>,
    map_year: i32,
) -> Result<BTreeMap<[u8; 2], NationalTrainKm>> {
    let ids: Vec<&str> = dataset["id"]
        .as_array()
        .context("JSON-stat id")?
        .iter()
        .map(|id| id.as_str().context("JSON-stat id"))
        .collect::<Result<_>>()?;
    let sizes: Vec<usize> = dataset["size"]
        .as_array()
        .context("JSON-stat size")?
        .iter()
        .map(|size| {
            size.as_u64()
                .map(|size| size as usize)
                .context("JSON-stat size")
        })
        .collect::<Result<_>>()?;
    ensure!(ids.len() == sizes.len(), "JSON-stat id and size differ");
    let categories: Vec<BTreeMap<&str, usize>> = ids
        .iter()
        .map(|id| {
            let index = dataset["dimension"][id]["category"]["index"]
                .as_object()
                .with_context(|| format!("JSON-stat dimension {id}"))?;
            index
                .iter()
                .map(|(code, position)| {
                    Ok((
                        code.as_str(),
                        position.as_u64().context("category index")? as usize,
                    ))
                })
                .collect()
        })
        .collect::<Result<_>>()?;
    // Every dimension but country, year and train type takes its total (one unit, one frequency).
    let mut fixed = vec![None; ids.len()];
    for (dimension, (id, codes)) in ids.iter().zip(&categories).enumerate() {
        fixed[dimension] = match *id {
            "geo" | "time" | "train" => continue,
            "unit" => codes.get("THS_TRKM"),
            _ if codes.len() == 1 => codes.values().next(),
            _ => codes.get("TOTAL"),
        }
        .copied()
        .map(Some)
        .with_context(|| format!("JSON-stat dimension {id}: no total"))?;
    }
    let position = |name: &str| {
        ids.iter()
            .position(|id| *id == name)
            .ok_or_else(|| anyhow!("JSON-stat has no {name} dimension"))
    };
    let (geo, time, train) = (position("geo")?, position("time")?, position("train")?);
    for bound in [*years.start(), *years.end()] {
        ensure!(
            categories[time].contains_key(bound.to_string().as_str()),
            "JSON-stat time has no {bound}"
        );
    }
    let values = dataset["value"].as_object().context("JSON-stat value")?;
    let mut countries = BTreeMap::<[u8; 2], NationalTrainKm>::new();
    let mut passenger_series = BTreeMap::<[u8; 2], BTreeMap<i32, f64>>::new();
    for (code, &geo_index) in &categories[geo] {
        let country = match *code {
            "EL" => *b"GR",
            "UK" => *b"GB",
            code if code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase()) => {
                [code.as_bytes()[0], code.as_bytes()[1]]
            }
            _ => continue,
        };
        for (category, slot) in ["TRN_PAS", "TRN_GD"].into_iter().enumerate() {
            let train_index = *categories[train]
                .get(slot)
                .with_context(|| format!("JSON-stat train has no {slot}"))?;
            for (year, &time_index) in &categories[time] {
                let year: i32 = year.parse().context("JSON-stat year")?;
                // The figure is the window's latest; its error reads the series before the window.
                if year > *years.end() {
                    continue;
                }
                let mut linear = 0;
                for (dimension, &size) in sizes.iter().enumerate() {
                    let index = match dimension {
                        d if d == geo => geo_index,
                        d if d == time => time_index,
                        d if d == train => train_index,
                        d => fixed[d].expect("fixed dimension"),
                    };
                    linear = linear * size + index;
                }
                let Some(thousands) = values.get(&linear.to_string()).and_then(Value::as_f64)
                else {
                    continue;
                };
                let days = NaiveDate::from_ymd_opt(year, 12, 31)
                    .context("JSON-stat year")?
                    .ordinal();
                if category == 0 {
                    passenger_series
                        .entry(country)
                        .or_default()
                        .insert(year, thousands);
                }
                if !years.contains(&year) {
                    continue;
                }
                let entry = countries.entry(country).or_default();
                let slot = if category == 0 {
                    &mut entry.passenger
                } else {
                    &mut entry.freight
                };
                if slot.is_none_or(|(latest, _)| latest < year) {
                    *slot = Some((year, thousands * 1000.0 / f64::from(days)));
                }
            }
        }
    }
    for (country, series) in &passenger_series {
        if let Some(national) = countries.get_mut(country)
            && let Some((year, _)) = national.passenger
        {
            national.passenger_error = passenger_error(series, year, map_year);
        }
    }
    Ok(countries)
}

#[cfg(test)]
#[path = "national_train_km_tests.rs"]
mod tests;
