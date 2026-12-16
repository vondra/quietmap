//! Express the measured section priors in the common preparation model, with no later country or lane
//! fit. The template declares the carriageways of motorways, trunk and primary roads and the links, at
//! the 2026 map's priors: the 2024 counts of these classes are the United States', whose trunk roads
//! are freeways and expressways, and their medians read 7 dB high against the counted trunk roads. It
//! declares the track's total too, split as the counted local roads are: those are public roads, and a
//! field or forest track is none (where the United States' inventory holds 95 % of the streets, it
//! holds 17 % of the tracks).

use super::write;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;

pub fn write_model(
    template: &Value,
    inputs: &crate::year::YearInputs,
    directory: &Path,
    rows: &[[f64; 3]; 6],
    weekday_factor: f64,
) -> Result<()> {
    let mut result = template.clone();
    let legal =
        crate::source_tables::CountryTable::<[u8; 4]>::read(inputs, crate::year::Kind::LegalSpeeds)
            .map_err(anyhow::Error::msg)?;
    let calibration = inputs
        .manifest
        .inputs
        .iter()
        .find(|input| input.kind == crate::year::Kind::RoadCalibration)
        .unwrap();
    ensure!(
        inputs
            .manifest
            .inputs
            .iter()
            .filter(|input| input.kind == crate::year::Kind::LegalSpeeds)
            .all(|input| calibration.depends_on.contains(&input.id)),
        "road calibration omits its legal-speed dependency"
    );
    for (country, speeds) in result["speed_transitions"]["countries"]
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("missing transition countries"))?
    {
        let code = country.parse::<u16>()?.to_le_bytes();
        *speeds = json!(legal.get(code).ok_or_else(|| anyhow::anyhow!(
            "no admitted legal speeds for transition country {country}"
        ))?);
    }
    let result = with_priors(result, rows, weekday_factor)?;
    write(directory, "road-preparation-model", &result)
}

/// dev4's class code of a track.
const TRACK: usize = 8;

/// The template with the fitted section priors of its classes beside the ones it declares.
fn with_priors(mut result: Value, rows: &[[f64; 3]; 6], weekday_factor: f64) -> Result<Value> {
    let mut declared = |key: &str| {
        let prior = (result.as_object_mut()).and_then(|template| template.remove(key));
        prior.ok_or_else(|| anyhow::anyhow!("missing {key} priors"))
    };
    let links: [[f64; 4]; 3] = serde_json::from_value(declared("links")?).context("link priors")?;
    let track: f64 = serde_json::from_value(declared("track")?).context("track prior")?;
    let motorcycle = result["demand"]["world"][0]
        .as_f64()
        .ok_or_else(|| anyhow::anyhow!("missing admitted fleet share"))?;
    let world = (0..10)
        .map(|class: usize| {
            // Local subtypes share the observed local-road population, a track only its vehicle mix.
            let [total, medium, heavy] = rows[class.min(5)];
            let total = if class == TRACK { track } else { total };
            let fractions = [
                1.0 - medium / 100.0 - heavy / 100.0 - motorcycle,
                medium / 100.0,
                heavy / 100.0,
                motorcycle,
            ];
            ensure!(
                fractions.iter().all(|v| v.is_finite() && *v >= 0.0),
                "incompatible admitted class shares"
            );
            Ok(fractions.map(|v| v * total))
        })
        .chain(links.map(Ok))
        .collect::<Result<Vec<_>>>()?;
    result["world"] = json!(world);
    result["regions"] = json!([]);
    result["lanes"] = json!([]);
    result["one_way_section_classes"] = json!([]);
    result["weekday_to_annual_factor"] = json!(weekday_factor);
    let model: crate::roads::model::Model = serde_json::from_value(result.clone())?;
    model.validate()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An untagged field or forest track, which no count holds, carries half a vehicle a day in both years'
    /// tables. The counted local roads' 200 had put 20 on every one, 39 dB Lden at 10 m in a quiet forest.
    #[test]
    fn an_uncounted_track_carries_the_same_prior_in_both_years() {
        let daily = |text: &str| {
            let model: crate::roads::model::Model = serde_json::from_str(text).unwrap();
            let mut track = crate::roads::tests::road(1);
            (track.class, track.access, track.direction) = (8, 0, 0);
            (track.source_id, track.count_origin_measured, track.basis) = (0, false, 0);
            let counts = crate::roads::allocation::allocate(&track, &[], &model).0;
            counts.iter().sum::<f64>()
        };
        let then = daily(include_str!(
            "../../../../years/tables/2024/road-preparation-model.json"
        ));
        let now = daily(include_str!(
            "../../../../years/tables/2026/road-preparation-model.json"
        ));
        assert!(
            (then - 0.5).abs() < 1e-9 && (now - 0.5).abs() < 1e-9,
            "{then} {now}"
        );
    }

    /// A count that gives a track's total alone fills its classes as before the track had its own total:
    /// as a counted local road's, whose mix the track's prior keeps.
    #[test]
    fn a_counted_tracks_missing_classes_are_filled_as_a_local_roads() {
        let table: crate::roads::model::Model = serde_json::from_str(include_str!(
            "../../../../years/tables/2024/road-preparation-model.json"
        ))
        .unwrap();
        let mut count = crate::roads::tests::observation();
        count.vehicle_classes = [None; 4];
        for total in (1..=80_000).map(|quarters| f64::from(quarters) / 4.0) {
            count.total = Some(total);
            assert_eq!(
                count.daily_classes(table.world[TRACK]).unwrap(),
                count.daily_classes(table.world[5]).unwrap(),
                "{total}"
            );
        }
    }

    /// The 2024 template and the class totals of the 2024 table make that table again, its
    /// carriageways and links the template's: an uncounted two-lane rural trunk road carries 3,918
    /// vehicles a day, not the 28,500 of the United States' expressways.
    #[test]
    fn the_calibration_writes_the_2024_table() {
        let read = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        let calibration = read(include_str!(
            "../../../../years/tables/2024/road-calibration.json"
        ));
        let table = read(include_str!(
            "../../../../years/tables/2024/road-preparation-model.json"
        ));
        let mut template = calibration["preparation"].clone();
        template["speed_transitions"] = table["speed_transitions"].clone();
        let flows = |model: &Value| -> Vec<[f64; 4]> {
            serde_json::from_value(model["world"].clone()).unwrap()
        };
        let published = flows(&table);
        let rows = std::array::from_fn(|class| {
            let [light, medium, heavy, motorcycles] = published[class];
            let total = light + medium + heavy + motorcycles;
            [total, 100.0 * medium / total, 100.0 * heavy / total]
        });
        let weekday_factor = table["weekday_to_annual_factor"].as_f64().unwrap();
        let mut written = with_priors(template, &rows, weekday_factor).unwrap();
        for (class, (written, published)) in flows(&written).iter().zip(&published).enumerate() {
            for (written, published) in written.iter().zip(published) {
                assert!((written - published).abs() < 1e-6, "class {class}");
            }
        }
        written["world"] = table["world"].clone();
        assert_eq!(written, table);
    }
}
