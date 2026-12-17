//! Public raster semantics and source precedence, selected by the year manifest.
use crate::year::Manifest;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum Band {
    Coverage,
    GroundHeight,
    Hardness,
    Sealing,
    TreeCover,
    TreeLoss,
    TreeHeight,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RasterSource {
    pub input: String,
    pub band: Band,
    pub horizontal_crs: String,
    pub vertical_crs: Option<u32>,
    #[serde(deserialize_with = "nodata")]
    pub nodata: Option<f64>,
    pub priority: u32,
    #[serde(default)]
    pub classes: BTreeMap<u16, u8>,
    #[serde(default)]
    pub feather_nodes: u32,
    pub datum_horizontal_crs: Option<String>,
    pub datum_area: Option<[f64; 4]>,
    pub loss_base_year: Option<i32>,
    pub loss_input: Option<String>,
    #[serde(default)]
    pub global_nearest: bool,
    pub antimeridian_input: Option<String>,
}

fn nodata<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Number(number) => number
            .as_f64()
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("invalid nodata number")),
        serde_json::Value::String(name) if name == "nan" => Ok(Some(f64::NAN)),
        _ => Err(serde::de::Error::custom(
            "nodata must be a number, null, or nan",
        )),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RasterPlan {
    pub sources: Vec<RasterSource>,
    pub runtime: super::runtime::RasterRuntime,
}

impl RasterPlan {
    pub fn validate(&self, manifest: &Manifest) -> Result<(), String> {
        let mut priorities = BTreeSet::new();
        // The shore is where the world models leave open water, read before the first national one.
        let ground = || self.sources.iter().filter(|s| s.band == Band::GroundHeight);
        let lowest_national = ground()
            .filter(|s| s.feather_nodes > 0)
            .map(|s| s.priority)
            .min();
        if let Some(world) = ground()
            .filter(|s| s.feather_nodes == 0)
            .find(|s| lowest_national.is_some_and(|national| s.priority > national))
        {
            return Err(format!(
                "world terrain model {} ranks above a national one",
                world.input
            ));
        }
        for source in &self.sources {
            if !manifest.inputs.iter().any(|i| i.id == source.input) {
                return Err(format!("raster source {} is not an input", source.input));
            }
            if !priorities.insert((source.band, source.priority)) {
                return Err(format!("duplicate raster priority for {:?}", source.band));
            }
            if source.horizontal_crs.is_empty()
                || source.nodata.is_some_and(|n| n.is_infinite())
                || source.classes.values().any(|v| *v > 100)
                || source.feather_nodes == 1
            {
                return Err(format!("invalid raster semantics for {}", source.input));
            }
            if (source.band != Band::GroundHeight
                && (source.feather_nodes != 0
                    || source.datum_horizontal_crs.is_some()
                    || source.datum_area.is_some()))
                || (source.band != Band::Hardness
                    && (!source.classes.is_empty() || source.global_nearest))
                || source.classes.keys().any(|code| *code > 255)
                || (source.antimeridian_input.is_some()
                    && !matches!(
                        source.band,
                        Band::Hardness | Band::TreeCover | Band::TreeLoss
                    ))
                || (source.global_nearest && source.antimeridian_input.is_some())
            {
                return Err(format!("inapplicable raster fields: {}", source.input));
            }
            if (source.band == Band::GroundHeight) != source.vertical_crs.is_some()
                || (source.band == Band::TreeLoss) != source.loss_base_year.is_some()
            {
                return Err(format!(
                    "missing or inappropriate datum/loss epoch: {}",
                    source.input
                ));
            }
            if let Some(loss) = &source.loss_input
                && (source.band != Band::TreeCover
                    || !self
                        .sources
                        .iter()
                        .any(|s| s.input == *loss && s.band == Band::TreeLoss))
            {
                return Err(format!("invalid forest loss input {loss}"));
            }
            if let Some(wrapped) = &source.antimeridian_input
                && !manifest
                    .inputs
                    .iter()
                    .any(|i| i.id == *wrapped && i.depends_on.contains(&source.input))
            {
                return Err(format!(
                    "antimeridian input {wrapped} must derive from {}",
                    source.input
                ));
            }
        }
        if self
            .sources
            .iter()
            .filter(|source| source.band == Band::Coverage)
            .count()
            != 1
        {
            return Err("raster plan needs exactly one land coverage".into());
        }
        let required: BTreeSet<_> = self
            .sources
            .iter()
            .map(|s| s.input.clone())
            .chain(
                self.sources
                    .iter()
                    .filter_map(|s| s.antimeridian_input.clone()),
            )
            .chain(std::iter::once(self.runtime.datum_input.clone()))
            // The country polygons bound each national terrain model to its own country.
            .chain(
                manifest
                    .inputs
                    .iter()
                    .filter(|i| i.kind == crate::year::Kind::PrepareRegions)
                    .map(|i| i.id.clone()),
            )
            .collect();
        let output = manifest
            .inputs
            .iter()
            .find(|i| i.kind == crate::year::Kind::Rasters)
            .ok_or("raster plan needs its output input")?;
        if output.depends_on.iter().cloned().collect::<BTreeSet<_>>() != required {
            return Err("raster dependencies differ from its plan".into());
        }
        self.runtime.validate()?;
        if !manifest
            .inputs
            .iter()
            .any(|i| i.id == self.runtime.datum_input)
        {
            return Err("unknown raster datum input".into());
        }
        for band in [
            Band::Coverage,
            Band::GroundHeight,
            Band::Hardness,
            Band::TreeCover,
            Band::TreeHeight,
        ] {
            if !self.sources.iter().any(|s| s.band == band) {
                return Err(format!("raster plan lacks {band:?}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
