//! Final single-receiver outdoor click reduction (keeps outdoor loudness, percentiles, shares,
//! and contributor ranking on the original click path).

use crate::aircraft::FlightPasses;
use crate::aircraft::boxes::FLIGHT_KINDS;
use crate::aircraft::flights::LoudFlight;
use crate::loudness::{FlightSound, curves, layer_curves, layer_sounds, place_loudness};
use crate::percentiles::{Group, Line, Percentiles, Resolution, click_lines};
use crate::place::Place;
use crate::place::io::DisplayCache;
use crate::place::reduce::{FinalPlace, build_layer_answers};
use crate::place::select::PlaceLayer;
use crate::selection::LayerSelection;
use crate::shares::row_shares;
use crate::update::{CONTRIBUTORS_SHOWN, Contributor, all_contributors, listed, set_unlisted};
use physics::bands::{PERIODS, lden_energy};
use physics::doc29::atmosphere::place_rates_db_per_m;
use tiles::sources::Layer;

/// Finalises loudness, percentiles, rows and shares for a single-receiver outdoor click.
pub(crate) fn finalize_single(
    layers: &mut [PlaceLayer],
    place: &Place,
    listed_flights: &[LoudFlight],
    flight_energy: [f64; PERIODS],
    flight_passes: &FlightPasses,
    flight_kinds: [f64; FLIGHT_KINDS],
    cache: &DisplayCache<'_>,
) -> Result<FinalPlace, String> {
    let mut layer_answers = build_layer_answers(layers, place);
    // Move each layer's single `LayerSelection` temporarily (zero cloning of contributor maps).
    let selections: Vec<LayerSelection> = layers
        .iter_mut()
        .map(|layer| std::mem::replace(&mut layer.receivers[0], LayerSelection::new(layer.layer)))
        .collect();
    let fields = |group: &Group| cache.record(group.display, group.layer);
    let passes = |group: &Group| cache.passes(group);
    let flight_lines = Line::flight_passes(flight_passes);
    let (lines, steady) = click_lines(&selections, &flight_lines, &passes)?;
    let flight_sound = FlightSound {
        energy: flight_energy,
        spectrum_db: Some(
            crate::aircraft::flights::heard_spectrum_energy(
                listed_flights,
                &place_rates_db_per_m(&place.weather.alpha_db_per_km),
            )
            .map(|v| 10.0 * v.log10()),
        ),
    };
    let sounds = layer_sounds(&selections);
    let place_curves = curves(&sounds, &flight_sound);
    let own_layer_curves = layer_curves(&sounds, &flight_sound);
    let groups: Vec<Group> = selections
        .iter()
        .flat_map(|selection| selection.contributors.values())
        .map(Contributor::group)
        .collect();
    let place_result = place_loudness(
        &groups,
        &sounds,
        (&place_curves, &own_layer_curves),
        &flight_lines,
        &passes,
        Resolution::CLICK,
    )?;
    let (heard, quiet): (Vec<&Contributor>, Vec<&Contributor>) =
        all_contributors(&selections).partition(|c| listed(c));
    let (mut rows, displays) = crate::rows::heard_rows(heard, &fields)?;
    let named: Vec<&Contributor> = rows.iter().flat_map(|r| r.parts.iter()).collect();
    let shares = row_shares(
        &selections,
        &named,
        (&lines, steady),
        &place_curves,
        Resolution::CLICK.bin_db,
    );
    crate::rows::rank_by_share(&mut rows, &shares.listed);
    let shown = rows.len().min(CONTRIBUTORS_SHOWN);
    let unlisted = rows[shown..].iter().flat_map(|row| row.parts.iter());
    set_unlisted(&mut layer_answers, unlisted.chain(quiet));
    let unlisted_share: f64 = rows[shown..].iter().filter_map(|row| row.share).sum();
    let rest_share = shares.rest + unlisted_share;
    rows.truncate(shown);
    let own_curves = |layer: Layer| {
        own_layer_curves
            .iter()
            .find(|(own, _)| *own == layer)
            .map_or(&place_curves, |(_, c)| c)
    };
    crate::rows::score_rows(&mut rows, &displays, &own_curves);
    if let Some(layer) = layer_answers
        .iter_mut()
        .find(|l| l.layer == Layer::Aircraft)
    {
        layer.share = Some(shares.aircraft);
    }
    for layer in &mut layer_answers {
        layer.nden_sone = place_result
            .layers
            .iter()
            .find(|(own, _)| *own == layer.layer)
            .and_then(|(_, n)| *n);
    }
    let aircraft_answer = selections[Layer::Aircraft as usize].answer_energy();
    let airport_ground: [f64; PERIODS] =
        std::array::from_fn(|p| (aircraft_answer[p] - flight_energy[p]).max(0.0));
    // Restore moved selections back onto `layers`.
    for (layer, selection) in layers.iter_mut().zip(selections) {
        layer.receivers[0] = selection;
    }
    let [airliners, jets, props, helis] = flight_kinds;
    Ok(FinalPlace {
        percentiles: Some(Percentiles::of(&place_result.distributions)),
        loudness: Some(place_result.place),
        rows,
        rest_share: Some(rest_share),
        aircraft_kinds: Some([airliners, jets, props, helis, lden_energy(&airport_ground)]),
        layers: layer_answers,
        facade_exposure: None,
    })
}
