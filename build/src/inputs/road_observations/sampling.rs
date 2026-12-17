//! Each count publisher's sampling design, declared from its documentation, set on its observations.

use crate::roads::observation::Observation;
use crate::roads::observation_sample::SamplingDesign;
use anyhow::{Result, anyhow, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;

/// How the publishers of `inputs` chose where to count, with the document that says so
/// (`stated` false where no reachable document states it and `statement` gives the assumption).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Declaration {
    inputs: Vec<String>,
    design: SamplingDesign,
    /// Observations of these publisher road categories (their class masks) follow another design:
    /// Czechia's census counts every motorway, class I and II road but only some class III roads.
    #[serde(default)]
    exceptions: Vec<Exception>,
    citation: String,
    statement: String,
    stated: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exception {
    road_class_mask: u16,
    design: SamplingDesign,
}

/// Every observation takes the design its input declares; an input without one is refused.
pub(super) fn apply(declarations: &[Declaration], rows: &mut [Observation]) -> Result<()> {
    let mut by_input = BTreeMap::new();
    for declaration in declarations {
        ensure!(
            declaration.design != SamplingDesign::Undeclared
                && declaration
                    .exceptions
                    .iter()
                    .all(|e| e.design != SamplingDesign::Undeclared)
                && declaration.citation.starts_with("https://")
                && !declaration.statement.is_empty(),
            "a sampling declaration needs a design, a cited document and its statement"
        );
        for input in &declaration.inputs {
            ensure!(
                by_input.insert(input.as_str(), declaration).is_none(),
                "{input}: two sampling declarations"
            );
        }
    }
    let assumed: Vec<&str> = declarations
        .iter()
        .filter(|d| !d.stated)
        .flat_map(|d| d.inputs.iter().map(String::as_str))
        .collect();
    if !assumed.is_empty() {
        eprintln!("road-counts: sampling design assumed, not stated, for {assumed:?}");
    }
    for row in rows {
        let declaration = by_input
            .get(row.input_id.as_str())
            .ok_or_else(|| anyhow!("{}: no declared sampling design", row.input_id))?;
        row.sample.design = declaration
            .exceptions
            .iter()
            .find(|e| e.road_class_mask == row.road_class_mask)
            .map_or(declaration.design, |e| e.design);
    }
    Ok(())
}

#[cfg(test)]
#[path = "sampling_tests.rs"]
mod tests;
