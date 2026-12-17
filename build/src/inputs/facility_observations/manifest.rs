//! Convert exactly the declared observation dependencies and reject unstable export-row identities.

use super::{InputSpec, Kind, YearInputs};
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

pub fn declared_sources<'a>(
    inputs: &'a YearInputs,
    recipes: &[InputSpec],
) -> Result<BTreeSet<&'a str>> {
    let declarations: Vec<_> = inputs
        .manifest
        .inputs
        .iter()
        .filter(|input| input.kind == Kind::FacilityObservations)
        .collect();
    let [declaration] = declarations.as_slice() else {
        anyhow::bail!("declare exactly one facility observations input");
    };
    ensure!(
        inputs
            .manifest
            .admitted(&declaration.id)
            .map_err(anyhow::Error::msg)?,
        "facility observation dependencies are not admitted"
    );
    let selected: BTreeSet<_> = inputs
        .manifest
        .inputs
        .iter()
        .filter(|input| {
            input.kind == Kind::PrepareIndustrialSites && declaration.depends_on.contains(&input.id)
        })
        .map(|input| input.id.as_str())
        .collect();
    ensure!(
        selected == recipes.iter().map(|recipe| recipe.input.as_str()).collect(),
        "facility recipes must match the observation input's declared register dependencies"
    );
    // ESRI export/republication regenerates these row numbers; they cannot link a facility across snapshots.
    for recipe in recipes {
        ensure!(
            !recipe.identities.iter().any(|name| matches!(
                name.to_ascii_lowercase().as_str(),
                "objectid" | "objectid_1" | "object_id" | "fid" | "fid_1" | "fid_12" | "oid"
            )),
            "{}: export row numbers are not facility identities",
            recipe.input
        );
    }
    Ok(selected)
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
