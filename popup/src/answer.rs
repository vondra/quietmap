//! Progressive noise answers at a clicked place (one outdoor receiver or all exposed façades of
//! an enclosing building) from prepared sources, aircraft, terrain, yearly weather and heatmap
//! surroundings.

use crate::place::run::PlaceRun;
use crate::place::setup::{ClickSetup, classify_click_and_anchor};
use crate::release::{Release, RingFiles};
use crate::surroundings::SurroundingsArchives;
use crate::update::Update;
use std::sync::OnceLock;
use tiles::geo::{LocalFrame, Mercator, TileId};
use tiles::sources::{Layer, Sources, display_fields};

/// Receiver height above the ground (END assessment height).
pub const RECEIVER_HEIGHT_M: f64 = 4.0;

#[derive(Default)]
pub struct Options {
    /// Evaluate every candidate and box at every receiver (exact reference); stop rules are off.
    pub exact: bool,
    /// The groups whose sound path the final update lists: every piece of them, each evaluated
    /// with certainty (an opened row's parts); none lists nothing.
    pub source: Vec<u64>,
    /// Of those, list only the piece of this rank (loudest first) with each ray's ground and walls.
    pub piece: Option<usize>,
    /// Resolved heatmap PMTiles archives for computing the 200 m outdoor surroundings mean.
    pub surroundings: Option<SurroundingsArchives>,
    /// The point is a house-number search result: standing outdoors, it opens the building
    /// beside it ([`crate::obstacles::Scene::building_of_place`]).
    pub address: bool,
}

/// Distance from `receiver` (click metres) to the edge of the block of rings up to `ring`.
fn covered_radius_m(frame: &LocalFrame, centre: TileId, ring: u32, receiver: [f64; 2]) -> f64 {
    let k = f64::from(ring);
    let origin = frame.to_mercator(receiver);
    let west = (origin.x - (f64::from(centre.x) - k)) * frame.east_m_per_unit;
    let east = (f64::from(centre.x) + k + 1.0 - origin.x) * frame.east_m_per_unit;
    let north = (origin.y - (f64::from(centre.y) - k)).max(0.0) * frame.north_m_per_unit;
    let south = (f64::from(centre.y) + k + 1.0 - origin.y).max(0.0) * frame.north_m_per_unit;
    let north = if f64::from(centre.y) - k <= 0.0 {
        f64::INFINITY
    } else {
        north
    };
    let south = if f64::from(centre.y) + k + 1.0 >= f64::from(tiles::geo::TILES_PER_AXIS) {
        f64::INFINITY
    } else {
        south
    };
    west.min(east).min(north).min(south)
}

/// The rings to read for a receiver at `receiver`: until `reach_m` is covered.
pub(crate) fn rings_needed(
    frame: &LocalFrame,
    centre: TileId,
    receiver: [f64; 2],
    reach_m: f64,
) -> u32 {
    (1..)
        .find(|&ring| covered_radius_m(frame, centre, ring, receiver) >= reach_m)
        .unwrap_or(1)
}

/// A source's display record in `sources` (the record of its attribute), its values named by its
/// layer's fields: what the visitor reads of it and where its traffic and events are read.
pub fn display_fields_of(
    sources: &Sources,
    attribute: u32,
    layer: Layer,
) -> Result<serde_json::Value, String> {
    let values = sources.display(attribute).map_err(|e| e.to_string())?;
    let object: serde_json::Map<String, serde_json::Value> = display_fields(layer)
        .iter()
        .map(|field| field.name.to_string())
        .zip(values)
        .collect();
    Ok(serde_json::Value::Object(object))
}

/// Answers a click in one unified ring loop over a place of weighted receivers: one outdoor point
/// of weight 1, or every exposed façade receiver of an exterior-anchored building.
pub fn answer(
    release: &Release,
    lat: f64,
    lon: f64,
    options: &Options,
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    let click_origin = Mercator::from_degrees(lat, lon);
    let click_r1_cell: OnceLock<RingFiles> = OnceLock::new();
    let anchor_r1_cell: OnceLock<RingFiles> = OnceLock::new();
    let setup = match classify_click_and_anchor(
        release,
        lat,
        lon,
        click_origin,
        options,
        started,
        &click_r1_cell,
        &anchor_r1_cell,
        emit,
    )? {
        ClickSetup::Answered => return Ok(()),
        ClickSetup::Resolved(resolved) => *resolved,
    };

    let outer_rings: Vec<OnceLock<RingFiles>> =
        (0..=setup.most_ground_rings.max(setup.most_aircraft_rings))
            .map(|_| OnceLock::new())
            .collect();
    let Some(mut run) = PlaceRun::init(
        release,
        lat,
        lon,
        click_origin,
        setup,
        options,
        started,
        &outer_rings,
        emit,
    )?
    else {
        return Ok(());
    };
    run.execute(emit)
}
