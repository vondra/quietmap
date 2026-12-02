//! Partial and final answer reduction for a place: exact single-receiver reduction outdoors, full
//! census under `--exact` or `<= 8` receivers (`place::census`), and stratified paired-difference
//! estimation above (`place::stratify`).

use crate::aircraft::FlightPasses;
use crate::aircraft::boxes::FLIGHT_KINDS;
use crate::aircraft::flights::LoudFlight;
use crate::building::{ExposedFacade, FacadeExposure};
use crate::candidates::Attributes;
use crate::evaluate::Receiver;
use crate::loudness::Loudness;
use crate::percentiles::{Group, Percentiles};
use crate::place::Place;
use crate::place::alone::score_building_rows;
use crate::place::census::census_reduce;
use crate::place::io::DisplayCache;
use crate::place::outdoor::finalize_single;
use crate::place::rows::merge_contributors;
use crate::place::select::{PlaceLayer, QUIET_LAYER_RATIO};
use crate::place::stratify::stratified_estimate;
use crate::place::stratify_plan::{PERIMETER_STRATA, ROUND_ONE_PICKS_PER_STRATUM};
use crate::place::walls::{WALL_ACTIVE_RATIO, prepare_retained};
use crate::rows::Row;
use crate::update::{
    CONTRIBUTORS_SHOWN, Contributor, LayerAnswer, listed, ranked_contributors, set_unlisted,
};
use physics::bands::{PERIODS, lden_energy};
use physics::doc29::atmosphere::place_rates_db_per_m;
use std::collections::{BTreeMap, BTreeSet};
use tiles::sources::Layer;

/// Small buildings (`<= 8` walls, matching Round 1's stratified sample size) run a full census in
/// one 8-thread wave; larger buildings use nested `8 -> 16` stratified walls with an all-wall pilot.
const CENSUS_LIMIT: usize = PERIMETER_STRATA * ROUND_ONE_PICKS_PER_STRATUM;

/// Finalised outputs returned to `answer::answer` for the update line.
pub(crate) struct FinalPlace {
    pub percentiles: Option<Percentiles>,
    pub loudness: Option<Loudness>,
    pub rows: Vec<Row>,
    pub rest_share: Option<f64>,
    pub aircraft_kinds: Option<[f64; 5]>,
    pub layers: Vec<LayerAnswer>,
    /// A building's most and least exposed façade receivers (the final update's).
    pub facade_exposure: Option<FacadeExposure>,
}

/// Sums shares for group keys absent from `merged` in deterministic `BTreeMap` order so
/// `rows + aircraft + rest` never drifts in the last bit across runs.
pub(crate) fn orphan_group_share(group_shares: &BTreeMap<u64, f64>, merged: &[Contributor]) -> f64 {
    let assigned: BTreeSet<u64> = merged.iter().map(|c| c.group_key).collect();
    group_shares
        .iter()
        .filter(|(key, _)| !assigned.contains(key))
        .map(|(_, &share)| share)
        .sum()
}

/// Ranks `contributors` by Lden energy, moves quiet and overflowing rows to `unlisted`, and
/// returns up to `CONTRIBUTORS_SHOWN` partial rows.
fn rank_partial_rows<'a>(
    contributors: impl IntoIterator<Item = &'a Contributor>,
    layer_answers: &mut [LayerAnswer],
) -> Vec<Row> {
    let (heard, quiet): (Vec<&Contributor>, Vec<&Contributor>) =
        contributors.into_iter().partition(|c| listed(c));
    let ranked = ranked_contributors(heard, |c| lden_energy(&c.energy));
    let shown = ranked.len().min(CONTRIBUTORS_SHOWN);
    set_unlisted(layer_answers, ranked[shown..].iter().copied().chain(quiet));
    ranked[..shown]
        .iter()
        .map(|&c| Row::of(c.clone()))
        .collect()
}

/// Computes partial-update layers and top-30 rows ranked by Lden energy.
pub(crate) fn partial_place(layers: &[PlaceLayer], place: &Place) -> FinalPlace {
    let mut layer_answers = build_layer_answers(layers, place);
    let rows = if place.is_outdoor() {
        rank_partial_rows(
            layers
                .iter()
                .filter(|l| l.layer != Layer::Aircraft)
                .flat_map(|l| l.receivers[0].contributors.values()),
            &mut layer_answers,
        )
    } else {
        let merged = merge_contributors(layers, place, None, None);
        rank_partial_rows(merged.iter(), &mut layer_answers)
    };
    FinalPlace {
        percentiles: None,
        loudness: None,
        rows,
        rest_share: None,
        aircraft_kinds: None,
        layers: layer_answers,
        facade_exposure: None,
    }
}

pub(crate) fn build_layer_answers(layers: &[PlaceLayer], place: &Place) -> Vec<LayerAnswer> {
    let n = place.receivers.len().max(1);
    layers
        .iter()
        .map(|l| {
            let candidates = if place.is_outdoor() {
                l.receivers[0].covered + l.receivers[0].pending.len()
            } else {
                l.candidates_seen
            };
            let evaluated = if place.is_outdoor() {
                l.receivers[0].evaluated
            } else {
                l.evaluated_pairs / n
            };
            LayerAnswer {
                layer: l.layer,
                energy: l.mean_energy(place),
                omitted_bound: l.mean_uncertainty(place),
                evaluated,
                candidates,
                nden_sone: None,
                share: None,
                unlisted: None,
                unlisted_sources: 0,
            }
        })
        .collect()
}

/// Finalises loudness, percentiles, contributor rows and aircraft kinds for `place`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_place(
    layers: &mut [PlaceLayer],
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    listed_flights: &[LoudFlight],
    flight_energy: &[[f64; PERIODS]],
    flight_passes: &[FlightPasses],
    flight_kinds: &[[f64; FLIGHT_KINDS]],
    attributes: &Attributes,
    cache: &DisplayCache<'_>,
    exact: bool,
    seed: u64,
) -> Result<FinalPlace, String> {
    if place.is_outdoor() {
        return finalize_single(
            layers,
            place,
            listed_flights,
            flight_energy[0],
            &flight_passes[0],
            flight_kinds[0],
            cache,
        );
    }

    let m = place.receivers.len();
    let rates = place_rates_db_per_m(&place.weather.alpha_db_per_km);
    let flight_spec_db = crate::aircraft::flights::heard_spectrum_energy(listed_flights, &rates)
        .map(|v| 10.0 * v.log10());

    let mut layer_answers = build_layer_answers(layers, place);
    let mean_flight_energy: [f64; PERIODS] = std::array::from_fn(|period| {
        place
            .receivers
            .iter()
            .enumerate()
            .map(|(rx, r)| r.weight * flight_energy[rx][period])
            .sum()
    });
    let ac_mean_total = layer_answers[Layer::Aircraft as usize].energy;
    let airport_ground_mean: [f64; PERIODS] =
        std::array::from_fn(|period| (ac_mean_total[period] - mean_flight_energy[period]).max(0.0));
    let total_mean_e: [f64; PERIODS] =
        std::array::from_fn(|p| layer_answers.iter().map(|l| l.energy[p]).sum());
    let total_mean_lden = lden_energy(&total_mean_e);
    // Airborne flights are already evaluated per wall by `AircraftState`; per-wall ground
    // selection for `Layer::Aircraft` only needs to run when airport ground sources themselves
    // clear the active/primary ratio against building total.
    let ground_energy_of = |li: usize| {
        if li == Layer::Aircraft as usize {
            airport_ground_mean
        } else {
            layer_answers[li].energy
        }
    };
    let wall_active: [bool; 6] = std::array::from_fn(|li| {
        lden_energy(&ground_energy_of(li)) >= WALL_ACTIVE_RATIO * total_mean_lden
    });
    let wall_primary: [bool; 6] = std::array::from_fn(|li| {
        lden_energy(&ground_energy_of(li)) >= QUIET_LAYER_RATIO * total_mean_lden
    });
    let prepared = if !exact {
        Some(prepare_retained(
            layers,
            &wall_active,
            &wall_primary,
            place,
            flight_energy,
            2.0 * place.receiver_radius_m() + 50.0,
        ))
    } else {
        None
    };

    let layer_energies: [[f64; PERIODS]; 6] = std::array::from_fn(|li| layer_answers[li].energy);
    let reduced = if exact || m <= CENSUS_LIMIT {
        census_reduce(
            layers,
            prepared.as_deref(),
            &wall_active,
            &wall_primary,
            place,
            receivers,
            flight_energy,
            flight_passes,
            flight_spec_db,
            attributes,
            cache,
            exact,
            seed,
        )?
    } else {
        stratified_estimate(
            layers,
            prepared.as_deref().expect("prepared"),
            &layer_energies,
            &wall_active,
            &wall_primary,
            place,
            receivers,
            flight_energy,
            flight_passes,
            flight_spec_db,
            attributes,
            cache,
            seed,
        )?
    };

    let merged = merge_contributors(
        layers,
        place,
        Some(&reduced.group_shares),
        Some((
            &reduced.energy_override,
            &reduced.complete_walls[..],
            &reduced.pilot_contributors[..],
        )),
    );
    let orphan_share = orphan_group_share(&reduced.group_shares, &merged);
    let (heard, quiet): (Vec<_>, Vec<_>) = merged.iter().partition(|c| listed(c));
    let quiet_share: f64 = quiet.iter().filter_map(|c| c.share).sum();
    let fields_fn = |g: &Group| cache.record(g.display, g.layer);
    let (mut rows, displays) = crate::rows::heard_rows(heard, &fields_fn)?;
    let shares_vec: Vec<f64> = rows
        .iter()
        .flat_map(|row| row.parts.iter().map(|p| p.share.unwrap_or(0.0)))
        .collect();
    crate::rows::rank_by_share(&mut rows, &shares_vec);
    let shown = rows.len().min(CONTRIBUTORS_SHOWN);
    let unlisted = rows[shown..].iter().flat_map(|row| row.parts.iter());
    set_unlisted(&mut layer_answers, unlisted.chain(quiet.iter().copied()));
    let unlisted_share: f64 = rows[shown..].iter().filter_map(|row| row.share).sum();
    let rest_share = reduced.rest_share_base + quiet_share + unlisted_share + orphan_share;
    rows.truncate(shown);

    let place_weights: Vec<f64> = place.receivers.iter().map(|r| r.weight).collect();
    score_building_rows(
        &mut rows,
        &displays,
        &reduced.complete_walls,
        &reduced.wall_weights,
        &reduced.pilots,
        &reduced.pilot_layer_curves,
        &place_weights,
    );

    if let Some(layer) = layer_answers
        .iter_mut()
        .find(|l| l.layer == Layer::Aircraft)
    {
        layer.share = Some(reduced.aircraft_share);
    }
    for layer in &mut layer_answers {
        layer.nden_sone = reduced.layer_ndens[layer.layer as usize];
    }

    let mut kinds_avg = [0.0; 5];
    for (rx, pr) in place.receivers.iter().enumerate() {
        let alpha = pr.weight;
        for (dst, &val) in kinds_avg[..FLIGHT_KINDS].iter_mut().zip(&flight_kinds[rx]) {
            *dst += alpha * val;
        }
    }
    kinds_avg[4] = lden_energy(&airport_ground_mean);

    let complete_facades: Vec<ExposedFacade> = (reduced.complete_energies.iter())
        .filter_map(|(&rx, &energy)| {
            let facade = place.receivers[rx].facade?;
            Some(ExposedFacade { facade, energy })
        })
        .collect();
    Ok(FinalPlace {
        percentiles: Some(reduced.percentiles),
        loudness: Some(reduced.loudness),
        rows,
        rest_share: Some(rest_share),
        aircraft_kinds: Some(kinds_avg),
        layers: layer_answers,
        facade_exposure: FacadeExposure::of(&complete_facades),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::percentiles::tests::contributor;
    use std::collections::HashMap;

    /// Absent keys are summed deterministically in `BTreeMap` order (zero cancellation drift when
    /// every key is assigned, exact sum when a pilot-only key is absent), and `pilot_contributors`
    /// metadata retains pilot-only sources in `merge_contributors`.
    #[test]
    fn orphan_share_is_exact_deterministic_and_pilot_metadata_preserves_key() {
        let mut group_shares = BTreeMap::new();
        group_shares.insert(1, 0.70);
        group_shares.insert(2, 0.10);
        group_shares.insert(3, 1e-16);

        let mut c1 = contributor(1, Layer::Road, 65.0, 20.0);
        c1.share = Some(0.70);
        let mut c3 = contributor(3, Layer::Road, 45.0, 20.0);
        c3.share = Some(1e-16);
        assert_eq!(
            orphan_group_share(&group_shares, &[c1.clone(), c3.clone()]),
            0.10
        );

        let mut c2 = contributor(2, Layer::Road, 55.0, 30.0);
        c2.share = Some(0.10);
        assert_eq!(
            orphan_group_share(&group_shares, &[c1, c2.clone(), c3]),
            0.0
        );

        let layers: Vec<PlaceLayer> = Layer::ALL.iter().map(|&l| PlaceLayer::new(l, 1)).collect();
        let origin = tiles::geo::Mercator::from_degrees(50.0, 14.0);
        let place = Place {
            frame: tiles::geo::LocalFrame::at(origin),
            centre: tiles::geo::TileId::containing(origin),
            anchor: origin,
            anchor_lat: 50.0,
            anchor_lon: 14.0,
            weather: physics::weather::PlaceWeather {
                favourable: physics::weather::FavourableProbability {
                    by_sector: [[0.5; physics::weather::SECTORS]; PERIODS],
                },
                alpha_db_per_km: [0.0; physics::bands::BANDS],
            },
            unmodelled: Vec::new(),
            receivers: vec![crate::place::PlaceReceiver {
                position: [0.0, 0.0],
                altitude_m: 4.0,
                reflection_db: 0.0,
                weight: 1.0,
                facade: None,
            }],
            rx_low: [0.0, 0.0],
            rx_high: [0.0, 0.0],
            building: None,
        };
        let energies = HashMap::from([(2u64, c2.energy)]);
        let merged = merge_contributors(
            &layers,
            &place,
            Some(&group_shares),
            Some((&energies, &[], &[c2])),
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].group_key, 2);
        assert_eq!(merged[0].share, Some(0.10));
    }
}
