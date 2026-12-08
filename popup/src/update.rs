//! One streamed update of a click: every layer's totals and account, the loudest contributor
//! groups, what was read, and the building a click stands in.

use crate::aircraft::flights::LoudFlight;
use crate::answer::RECEIVER_HEIGHT_M;
use crate::building::{BuildingClick, FacadeExposure};
use crate::candidates::DisplayRef;
use crate::listing::EvaluatedPiece;
use crate::obstacles::Footprint;
use crate::scene::Ground;
use crate::selection::LayerSelection;
use physics::bands::lden_energy;
use physics::bands::{BANDS, PERIODS};
use tiles::geo::LocalFrame;
use tiles::sources::Layer;

/// Contributors listed per answer.
pub const CONTRIBUTORS_SHOWN: usize = 30;

/// A layer's state after a ring.
pub struct LayerAnswer {
    pub layer: Layer,
    pub energy: [f64; PERIODS],
    /// Sum of the bounds of the candidates left out.
    pub omitted_bound: [f64; PERIODS],
    pub evaluated: usize,
    pub candidates: usize,
    /// The aircraft layer's own Nden, its flights and its ground operations alone (the final
    /// update's): shown when its row opens.
    pub nden_sone: Option<f64>,
    /// The aircraft row's share of the click's loudness (the final update's): what ranks it, one
    /// row, in the visitor's list.
    pub share: Option<f64>,
    /// A ground layer's energy beyond the contributors sent: the list's last row.
    pub unlisted: Option<[f64; PERIODS]>,
    /// How many contributors that energy is of.
    pub unlisted_sources: usize,
}

/// One contributor group (sources sharing a display group key).
#[derive(Clone)]
pub struct Contributor {
    pub group_key: u64,
    pub layer: Layer,
    pub energy: [f64; PERIODS],
    /// Its A-weighted energy per octave band, each period's times the period's hours: what one of
    /// its events is heard at (a range's shot, `json::shot_bands_db`).
    pub band_hours: [f64; BANDS],
    /// Its energy per meteorological state, kept apart by its pieces' favourable shares.
    pub weather: crate::percentiles::Weather,
    /// Its nearest piece's horizontal distance, as its row shows it.
    pub distance_m: f64,
    /// Its nearest piece's emitters' distance from the receiver, which its passes are heard at
    /// (`Received::slant_distance_m`).
    pub slant_distance_m: f64,
    /// Its loudest piece's display record, and that piece's Lden energy: a group's segments carry
    /// their own flows (a way's AADT 3 to 768 along it at Dobříš), and the loudest is the one its
    /// passes are heard by, whatever order its pieces come in.
    pub display: DisplayRef,
    pub display_lden: f64,
    /// Its loudest evaluated pieces (ends in the click's frame, equal for a point) with their
    /// Lden-weighted energies: what the map shows of it while the click is computed.
    pub pieces: Vec<([[f64; 2]; 2], f64)>,
    /// All of it within the reach as lines (the final update's): what the map shows then.
    pub lines: crate::lines::Lines,
    /// How it is heard: its passes per hour and whether they run together (the final update's;
    /// `None` for a steady source).
    pub heard: Option<crate::percentiles::Heard>,
    /// Its own Nden, alone (the final update's), shown when its row opens.
    pub nden_sone: Option<f64>,
    /// Its share of the click's loudness (the final update's): what ranks it in the visitor's list.
    pub share: Option<f64>,
    /// How its sound reaches the receiver, summed over its evaluated pieces.
    pub path: crate::evaluate::Path,
}

/// Pieces a contributor keeps for the map.
pub const CONTRIBUTOR_PIECES: usize = 24;

pub struct Statistics {
    pub rings_read: u32,
    /// The payloads read: the tiles holding something (each whole), the weather table and the
    /// flight tracks' files; the square files' directories, 536 bytes each, are not counted.
    pub reads: usize,
    pub bytes: u64,
    pub read_seconds: f64,
    /// Parsing tiles and bounding candidates.
    pub candidate_seconds: f64,
    /// The full physics of the selected candidates (and the façade choice).
    pub evaluate_seconds: f64,
    pub elapsed_seconds: f64,
}

/// One streamed update.
pub struct Update<'u> {
    pub partial: bool,
    /// The levels exceeded 10, 50 and 90 % of the time (the final update's; none for a building
    /// without a façade).
    pub percentiles: Option<crate::percentiles::Percentiles>,
    /// How loud the click sounds, Nden (the final update's).
    pub loudness: Option<crate::loudness::Loudness>,
    /// Its share of the click's loudness (the final update's).
    pub rest_share: Option<f64>,
    /// What the aircraft layer is made of, Lden energies (final update): airliners, regional and
    /// business jets, propeller aircraft, helicopters, airport ground operations.
    pub aircraft_kinds: Option<[f64; 5]>,
    /// What flies over the receiver (from the first update on).
    pub aircraft_events: Option<tiles::aircraft_events::EventCell>,
    pub lat: f64,
    pub lon: f64,
    pub frame: LocalFrame,
    pub receiver_altitude_m: f64,
    /// The receiver reflection bonus of the surroundings (dB).
    pub reflection_db: f64,
    /// The place's weather (the final update's): favourable propagation by period and direction,
    /// and the air's absorption.
    pub weather: Option<physics::weather::PlaceWeather>,
    /// The building the place answers for, and its footprint in `frame` (the outline the map
    /// draws).
    pub building: Option<(BuildingClick, &'u Footprint)>,
    /// Its most and least exposed façade receivers (the final update's).
    pub facade_exposure: Option<FacadeExposure>,
    /// Outdoor surroundings mean out to 200 m (final update, when heatmap archives are supplied).
    pub surroundings: Option<crate::surroundings::Surroundings>,
    pub layers: Vec<LayerAnswer>,
    /// The visitor's list, its rows.
    pub rows: Vec<crate::rows::Row>,
    /// The loudest flights so far.
    pub flights: Vec<LoudFlight>,
    /// The asked source's loudest pieces, loudest first, and how all of it arrives (final update,
    /// when asked for).
    pub pieces: Vec<EvaluatedPiece>,
    pub arrival: Option<crate::listing::Arrival>,
    pub statistics: Statistics,
    /// The display record of a contributor: its display fields by name.
    pub display_record: &'u dyn Fn(DisplayRef, Layer) -> Result<serde_json::Value, String>,
}

pub fn layer_answers(selections: &[LayerSelection]) -> Vec<LayerAnswer> {
    selections
        .iter()
        .map(|selection| LayerAnswer {
            layer: selection.layer,
            energy: selection.answer_energy(),
            omitted_bound: selection.uncertainty(),
            evaluated: selection.evaluated,
            candidates: selection.covered + selection.pending.len(),
            nden_sone: None,
            share: None,
            unlisted: None,
            unlisted_sources: 0,
        })
        .collect()
}

/// Whether the visitor's list may name a ground contributor: above 0 dB Lden (the popup's display
/// floor; those below go to their layer's unlisted part).
pub fn listed(contributor: &Contributor) -> bool {
    lden_energy(&contributor.energy) > 1.0
}

/// Each ground layer's part the list leaves out: the `unlisted` contributors' energy and their
/// number. Every evaluated piece is in a contributor, so nothing else is left.
pub fn set_unlisted<'c>(
    layers: &mut [LayerAnswer],
    unlisted: impl Iterator<Item = &'c Contributor>,
) {
    for layer in layers
        .iter_mut()
        .filter(|layer| layer.layer != Layer::Aircraft)
    {
        layer.unlisted = Some([0.0; PERIODS]);
        layer.unlisted_sources = 0;
    }
    for contributor in unlisted {
        let Some(layer) = layers
            .iter_mut()
            .find(|layer| layer.layer == contributor.layer)
        else {
            continue;
        };
        let Some(energy) = layer.unlisted.as_mut() else {
            continue;
        };
        for (sum, value) in energy.iter_mut().zip(contributor.energy) {
            *sum += value;
        }
        layer.unlisted_sources += 1;
    }
}

/// Every contributor, the loudest first by `key` (a partial update's list: its Lden energy).
pub fn ranked_contributors<C: std::borrow::Borrow<Contributor>>(
    mut contributors: Vec<C>,
    key: impl Fn(&Contributor) -> f64,
) -> Vec<C> {
    contributors.sort_by(|a, b| {
        let (a, b) = (a.borrow(), b.borrow());
        key(b)
            .total_cmp(&key(a))
            .then(a.group_key.cmp(&b.group_key))
    });
    contributors
}

/// Every ground contributor: the aircraft layer is one row of the list, its airports' ground
/// operations within it.
pub fn all_contributors(selections: &[LayerSelection]) -> impl Iterator<Item = &Contributor> {
    selections
        .iter()
        .filter(|selection| selection.layer != Layer::Aircraft)
        .flat_map(|selection| selection.contributors.values())
}

/// The one and final update of a building without an exposed façade: no levels.
#[allow(clippy::too_many_arguments)]
pub fn empty_answer(
    lat: f64,
    lon: f64,
    frame: LocalFrame,
    ground: &Ground,
    building: (BuildingClick, &Footprint),
    selections: &[LayerSelection],
    surroundings: Option<crate::surroundings::Surroundings>,
    (reads, bytes, read_seconds, started): (usize, u64, f64, std::time::Instant),
    emit: &mut dyn FnMut(&Update) -> Result<(), String>,
) -> Result<(), String> {
    let no_display = |_: DisplayRef, _: Layer| -> Result<serde_json::Value, String> {
        Err("a building without an exposed façade shows no contributors".into())
    };
    emit(&Update {
        partial: false,
        percentiles: None,
        loudness: None,
        rest_share: None,
        aircraft_kinds: None,
        aircraft_events: None,
        lat,
        lon,
        frame,
        receiver_altitude_m: ground.at([0.0, 0.0])?.height_m + RECEIVER_HEIGHT_M,
        reflection_db: 0.0,
        weather: None,
        building: Some(building),
        facade_exposure: None,
        surroundings,
        layers: layer_answers(selections),
        rows: Vec::new(),
        flights: Vec::new(),
        pieces: Vec::new(),
        arrival: None,
        statistics: Statistics {
            rings_read: 1,
            reads,
            bytes,
            read_seconds,
            candidate_seconds: 0.0,
            evaluate_seconds: 0.0,
            elapsed_seconds: started.elapsed().as_secs_f64(),
        },
        display_record: &no_display,
    })
}
