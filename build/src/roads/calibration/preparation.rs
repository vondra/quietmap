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
#[path = "preparation_tests.rs"]
mod tests;
