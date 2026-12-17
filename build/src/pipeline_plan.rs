//! Ordered raw preparation stages, their per-step properties and spatial dependency rings.
use crate::{dev4::Square, year::Kind};
use std::collections::BTreeSet;

/// How a completed non-native step's output is published into the year root.
#[derive(Clone, Copy)]
pub(crate) enum Publish {
    Output(&'static str),
    Subdir(&'static str, &'static str),
    OptionalSubdir(&'static str),
}

pub(crate) struct Step {
    pub name: &'static str,
    pub dependencies: &'static [&'static str],
    pub binding: Option<Kind>,
    pub radius: Option<usize>,
    pub native: bool,
    pub scratch: bool,
    pub progress: bool,
    pub resumable: bool,
    pub composed: bool,
    pub road_library_path: bool,
    pub extra_args: &'static [(&'static str, &'static str)],
    pub forward_options: &'static [&'static str],
    pub sibling_families: &'static [&'static str],
    pub publish: Option<Publish>,
}

impl Step {
    const fn new(name: &'static str, dependencies: &'static [&'static str]) -> Self {
        Self {
            name,
            dependencies,
            binding: None,
            radius: None,
            native: false,
            scratch: false,
            progress: false,
            resumable: false,
            composed: false,
            road_library_path: false,
            extra_args: &[],
            forward_options: &[],
            sibling_families: &[],
            publish: None,
        }
    }
    const fn binding(mut self, kind: Kind) -> Self {
        self.binding = Some(kind);
        self
    }
    const fn radius(mut self, radius: usize) -> Self {
        self.radius = Some(radius);
        self
    }
    const fn native(mut self) -> Self {
        self.native = true;
        self
    }
    const fn scratch(mut self) -> Self {
        self.scratch = true;
        self
    }
    const fn progress(mut self) -> Self {
        self.progress = true;
        self
    }
    const fn resumable(mut self) -> Self {
        self.resumable = true;
        self
    }
    const fn composed(mut self) -> Self {
        self.composed = true;
        self
    }
    const fn road_library_path(mut self) -> Self {
        self.road_library_path = true;
        self
    }
    const fn extra_args(mut self, args: &'static [(&'static str, &'static str)]) -> Self {
        self.extra_args = args;
        self
    }
    const fn forward(mut self, options: &'static [&'static str]) -> Self {
        self.forward_options = options;
        self
    }
    const fn siblings(mut self, families: &'static [&'static str]) -> Self {
        self.sibling_families = families;
        self
    }
    const fn publish(mut self, publish: Publish) -> Self {
        self.publish = Some(publish);
        self
    }
}

use Kind::*;
const STEPS: &[Step] = &[
    Step::new("osm-regions", &[]).binding(PrepareRegions),
    Step::new("osm", &["osm-regions"])
        .binding(OsmGeography)
        .radius(3)
        .scratch()
        .siblings(&["railway-ways", "train-routes"]),
    Step::new("structure-observations", &[])
        .binding(StructureObservations)
        .radius(2),
    // A fit of the year's own surveyed buildings, over the squares structures prepares.
    Step::new("structure-height-model", &["osm", "structure-observations"])
        .binding(StructureHeightModel)
        .radius(2),
    Step::new(
        "structures",
        &["osm", "structure-observations", "structure-height-model"],
    )
    .binding(Structures)
    .radius(2),
    // A fit of the year's own mapped roads, before the sources that read it.
    Step::new("tagged-speed-table", &["osm", "structures"]).binding(TaggedSpeeds),
    Step::new("facility-observations", &["osm-regions"]).binding(FacilityObservations),
    Step::new("facilities", &["osm", "facility-observations"])
        .binding(Facilities)
        .radius(2),
    Step::new("road-observations", &[])
        .binding(RoadObservations)
        .road_library_path(),
    Step::new("roads", &["osm", "structures", "road-observations"]).radius(1),
    Step::new("rail-movements", &[])
        .binding(RailFlows)
        .scratch(),
    Step::new(
        "prepare-railways",
        &["osm-regions", "osm", "rail-movements"],
    )
    .radius(1),
    Step::new("ships", &[]).binding(Ships).radius(0),
    Step::new("prepare-rasters", &["osm-regions"])
        .binding(Rasters)
        .radius(3)
        .resumable(),
    Step::new("weather", &[])
        .binding(Weather)
        .publish(Publish::Output("weather")),
    Step::new("geoid", &[]).binding(Geoid),
    Step::new("bus", &[]).binding(Bus).scratch(),
    Step::new("worship", &[]).binding(Worship).scratch(),
    Step::new("venues", &[]).binding(Venues).scratch(),
    Step::new("lodgings", &[]).binding(Lodgings).scratch(),
    // A fit of the year's own lodgings and buildings, before the traffic that reads it.
    Step::new("hotel-trip-rate", &["lodgings", "structures"]).binding(HotelTripRate),
    // A fit of the year's mapped places and dated seating surveys, before the sources.
    Step::new("venue-seating-table", &["structures", "venues"]).binding(VenueSeating),
    Step::new(
        "prepared",
        &["osm", "structures", "roads", "prepare-railways"],
    )
    .binding(Prepared)
    .radius(1)
    .composed(),
    Step::new("terrain", &["prepare-rasters"])
        .binding(Terrain)
        .radius(2)
        .native(),
    Step::new("terrain-fine", &["terrain"]).radius(0).native(),
    Step::new("obstacles", &["structures"]).radius(0).native(),
    Step::new("aircraft-segments", &["prepare-rasters", "geoid"])
        .binding(Segments)
        .scratch()
        .resumable()
        .forward(&["threads", "boxes"]),
    Step::new("aircraft-shuffle", &["aircraft-segments"])
        .binding(Shuffled)
        .radius(0)
        .resumable()
        .extra_args(&[("halo", "yes")]),
    Step::new("airport-traffic", &["osm", "aircraft-segments", "terrain"])
        .binding(AirportTraffic)
        .radius(0)
        .publish(Publish::OptionalSubdir("rolls")),
    // A fit of the year's own prepared railways to the national train-km.
    Step::new("train-scale-table", &["prepared"]).binding(TrainScales),
    Step::new("traffic", &["prepared", "hotel-trip-rate"])
        .binding(RoadTraffic)
        .radius(1)
        .resumable(),
    // Fits of the year's counted roads and the trips its buildings make, before the sources.
    Step::new("building-road-models", &["prepared", "traffic"]).binding(BuildingRoadModels),
    Step::new(
        "road-reference-counts",
        &["prepared", "traffic", "building-road-models"],
    )
    .binding(RoadReferenceCounts),
    // A fit of the year's own mapped bus lines and building trips to dated timetables.
    Step::new("bus-model-table", &["prepared", "traffic", "bus"]).binding(BusModels),
    Step::new(
        "sources",
        &[
            "prepared",
            "tagged-speed-table",
            "train-scale-table",
            "bus-model-table",
            "facilities",
            "traffic",
            "building-road-models",
            "road-reference-counts",
            "airport-traffic",
            "ships",
            "terrain",
            "bus",
            "worship",
            "venues",
            "venue-seating-table",
        ],
    )
    .radius(0)
    .native(),
    Step::new("source-outlines", &["facilities"])
        .radius(2)
        .publish(Publish::Output("source-outlines.sqlite")),
    Step::new(
        "aircraft-boxes",
        &["aircraft-shuffle", "terrain", "weather"],
    )
    .radius(0)
    .native()
    .progress()
    .resumable()
    .extra_args(&[("kind", "aircraft,aircraft-far")])
    .forward(&["memory-gb"]),
    Step::new(
        "aircraft-events",
        &["aircraft-shuffle", "terrain", "weather"],
    )
    .radius(0)
    .native()
    .progress()
    .resumable()
    .forward(&["memory-gb"]),
    Step::new("aircraft-tracks", &["aircraft-segments"])
        .resumable()
        .publish(Publish::Subdir("aircraft-tracks", "aircraft-tracks")),
];

pub(crate) fn steps() -> &'static [Step] {
    STEPS
}

pub(crate) fn step(name: &str) -> Option<&'static Step> {
    STEPS.iter().find(|step| step.name == name)
}

pub(crate) fn check_generated_aliases(
    manifest: &crate::year::Manifest,
    sources: &std::path::Path,
) -> anyhow::Result<()> {
    let produced = produced_kinds();
    let conflicts: Vec<_> = manifest
        .inputs
        .iter()
        .filter(|input| produced.contains(&input.kind))
        .filter(|input| {
            let alias = sources.join(&manifest.year).join(&input.id);
            let siblings = STEPS
                .iter()
                .find(|step| step.binding == Some(input.kind))
                .map_or(&[][..], |step| step.sibling_families);
            alias.symlink_metadata().is_ok()
                || siblings.iter().any(|family| {
                    crate::osm::year_sibling_path(&alias, family)
                        .is_ok_and(|path| path.symlink_metadata().is_ok())
                })
        })
        .map(|input| &input.id)
        .collect();
    anyhow::ensure!(
        conflicts.is_empty(),
        "stage only publisher inputs and models; the year runner produces {conflicts:?}"
    );
    Ok(())
}

pub(crate) fn check_publisher_inputs(inputs: &crate::year::YearInputs) -> anyhow::Result<()> {
    let produced = produced_kinds();
    let mut declared = BTreeSet::new();
    let mut admitted = BTreeSet::new();
    for input in &inputs.manifest.inputs {
        if produced.contains(&input.kind) {
            continue;
        }
        declared.insert(input.kind);
        if inputs
            .manifest
            .admitted(&input.id)
            .map_err(anyhow::Error::msg)?
        {
            admitted.insert(input.kind);
            inputs.by_id(&input.id).map_err(anyhow::Error::msg)?;
        }
    }
    for kind in declared.difference(&admitted) {
        anyhow::ensure!(
            inputs.manifest.unavailable.iter().any(|i| i.kind == *kind),
            "year {}: no admitted publisher input or declared absence for {kind}",
            inputs.manifest.year
        );
    }
    Ok(())
}

/// Kinds the year run produces: never staged, published from the run where they are tables.
pub(crate) fn produced_kinds() -> BTreeSet<Kind> {
    STEPS.iter().filter_map(|step| step.binding).collect()
}

pub(crate) fn context(squares: &[Square], radius: usize) -> Vec<Square> {
    let mut result: BTreeSet<_> = squares.iter().copied().collect();
    for _ in 0..radius {
        result = result
            .into_iter()
            .flat_map(Square::with_neighbours)
            .collect();
    }
    result.into_iter().collect()
}
