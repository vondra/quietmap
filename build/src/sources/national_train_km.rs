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
mod tests {
    use super::*;
    use serde_json::json;

    /// A figure's error is the median of its last four changes neither end of which falls in
    /// 2020-2022, times one plus its age before the map's year: a 2024 figure on the 2026 map
    /// errs three times its changes' median; fewer than four such changes give none.
    #[test]
    fn the_error_reads_changes_outside_the_pandemic_and_grows_with_the_figures_age() {
        let series: BTreeMap<i32, f64> = [
            (2015, 100.0),
            (2016, 101.0),
            (2017, 103.02),
            (2018, 106.1106),
            (2019, 107.171706),
            (2020, 80.0),
            (2021, 90.0),
            (2022, 95.0),
            (2023, 110.0),
            (2024, 112.2),
        ]
        .into_iter()
        .collect();
        let error = passenger_error(&series, 2024, 2026).unwrap();
        // 2024 +2 %, 2019 +1 %, 2018 +3 %, 2017 +2 %: 2023's change from 2022 does not count.
        assert_eq!((error.year, error.age), (2024, 2));
        assert!((error.error - 3.0 * 0.02).abs() < 1e-9, "{error:?}");
        assert!(passenger_error(&series, 2018, 2024).is_none());
    }

    /// The latest year within the interval, a day of it; Eurostat's EL and UK, no aggregates.
    #[test]
    fn national_train_km_reads_eurostat_json_stat() {
        let index = |codes: &[&str]| {
            serde_json::Value::Object(
                codes
                    .iter()
                    .enumerate()
                    .map(|(i, code)| (code.to_string(), json!(i)))
                    .collect(),
            )
        };
        let (trains, geos, years) = (
            ["TOTAL", "TRN_GD", "TRN_PAS"],
            ["CZ", "EL", "EU27_2020", "UK"],
            ["2019", "2023", "2024", "2025"],
        );
        let mut values = serde_json::Map::new();
        let mut put = |train: usize, geo: usize, year: usize, value: f64| {
            values.insert(((train * 4 + geo) * 4 + year).to_string(), json!(value));
        };
        put(2, 0, 2, 141_622.0);
        put(2, 0, 3, 142_002.0);
        put(1, 0, 1, 29_898.0);
        put(2, 1, 0, 9_531.0);
        put(2, 1, 1, 6_090.0);
        put(1, 2, 2, 1.0);
        put(1, 3, 0, 33_941.0);
        put(0, 3, 0, 594_460.0);
        let dataset = json!({
            "id": ["freq", "unit", "train", "geo", "time"],
            "size": [1, 1, 3, 4, 4],
            "dimension": {
                "freq": {"category": {"index": index(&["A"])}},
                "unit": {"category": {"index": index(&["THS_TRKM"])}},
                "train": {"category": {"index": index(&trains)}},
                "geo": {"category": {"index": index(&geos)}},
                "time": {"category": {"index": index(&years)}},
            },
            "value": values,
        });
        let national = from_eurostat(&dataset, 2019..=2024, 2024).unwrap();
        assert_eq!(national.len(), 3);
        assert_eq!(
            national[b"CZ"].passenger,
            Some((2024, 141_622_000.0 / 366.0))
        );
        assert_eq!(national[b"CZ"].freight, Some((2023, 29_898_000.0 / 365.0)));
        assert_eq!(national[b"GR"].passenger, Some((2023, 6_090_000.0 / 365.0)));
        assert_eq!(national[b"GR"].freight, None);
        assert_eq!(national[b"GB"].freight, Some((2019, 33_941_000.0 / 365.0)));
        assert_eq!(national[b"GB"].passenger, None);
        assert!(from_eurostat(&dataset, 2004..=2024, 2024).is_err());
    }
}
