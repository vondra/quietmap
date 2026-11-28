//! Partial and final answer reduction for a place: exact single-receiver reduction outdoors, full
//! census under `--exact` or `<= 8` receivers, and stratified paired-difference estimation above.

use crate::aircraft::FlightPasses;
use crate::aircraft::boxes::FLIGHT_KINDS;
use crate::aircraft::flights::LoudFlight;
use crate::candidates::Attributes;
use crate::distribution::Distribution;
use crate::evaluate::Receiver;
use crate::loudness::{FlightSound, Loudness, curves, layer_curves, layer_sounds, place_loudness};
use crate::percentiles::{Group, Line, Percentiles, Resolution, click_lines};
use crate::place::Place;
use crate::place::io::DisplayCache;
use crate::place::pilot::{ReducedBuilding, WallFinal, finish_wall_from_sels};
use crate::place::rows::{merge_contributors, score_building_rows};
use crate::place::select::{PlaceLayer, QUIET_LAYER_RATIO};
use crate::place::stratify::stratified_estimate;
use crate::place::walls::{WALL_ACTIVE_RATIO, complete_wall_selections, prepare_retained};
use crate::rows::Row;
use crate::selection::LayerSelection;
use crate::shares::row_shares;
use crate::update::{
    CONTRIBUTORS_SHOWN, Contributor, LayerAnswer, all_contributors, listed, ranked_contributors,
    set_unlisted,
};
use physics::bands::{PERIODS, lden_energy};
use physics::doc29::atmosphere::place_rates_db_per_m;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use tiles::sources::Layer;

/// Small buildings (`<= 8` walls) run a full census in one 8-thread wave; larger buildings use
/// nested `8 -> 16` perimeter-stratified walls with a MAP-resolution pilot at all `M` walls.
const CENSUS_LIMIT: usize = 8;

/// Finalised outputs returned to `answer::answer` for the update line.
pub(crate) struct FinalPlace {
    pub percentiles: Option<Percentiles>,
    pub loudness: Option<Loudness>,
    pub rows: Vec<Row>,
    pub rest_share: Option<f64>,
    pub aircraft_kinds: Option<[f64; 5]>,
    pub layers: Vec<LayerAnswer>,
}

/// Computes partial-update layers and top-30 rows ranked by Lden energy.
pub(crate) fn partial_place(layers: &[PlaceLayer], place: &Place) -> FinalPlace {
    let mut layer_answers = build_layer_answers(layers, place);
    let rows = if place.is_single() {
        let sels: Vec<&LayerSelection> = layers.iter().map(|l| &l.receivers[0]).collect();
        let (heard, quiet): (Vec<&Contributor>, Vec<&Contributor>) = sels
            .iter()
            .filter(|s| s.layer != Layer::Aircraft)
            .flat_map(|s| s.contributors.values())
            .partition(|c| listed(c));
        let ranked = ranked_contributors(heard, |c| lden_energy(&c.energy));
        let shown = ranked.len().min(CONTRIBUTORS_SHOWN);
        set_unlisted(
            &mut layer_answers,
            ranked[shown..].iter().copied().chain(quiet),
        );
        ranked[..shown]
            .iter()
            .map(|&c| Row::of(c.clone()))
            .collect()
    } else {
        let merged = merge_contributors(layers, place, None, None);
        let (heard, quiet): (Vec<_>, Vec<_>) = merged.iter().partition(|c| listed(c));
        let ranked = ranked_contributors(heard, |c| lden_energy(&c.energy));
        let shown = ranked.len().min(CONTRIBUTORS_SHOWN);
        set_unlisted(
            &mut layer_answers,
            ranked[shown..].iter().copied().chain(quiet),
        );
        ranked[..shown]
            .iter()
            .map(|&c| Row::of(c.clone()))
            .collect()
    };
    FinalPlace {
        percentiles: None,
        loudness: None,
        rows,
        rest_share: None,
        aircraft_kinds: None,
        layers: layer_answers,
    }
}

pub(crate) fn build_layer_answers(layers: &[PlaceLayer], place: &Place) -> Vec<LayerAnswer> {
    let n = place.receivers.len().max(1);
    layers
        .iter()
        .map(|l| {
            let candidates = if place.is_single() {
                l.receivers[0].covered + l.receivers[0].pending.len()
            } else {
                l.candidates_seen
            };
            let evaluated = if place.is_single() {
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
    if place.is_single() {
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
    let total_mean_e: [f64; PERIODS] =
        std::array::from_fn(|p| layers.iter().map(|l| l.mean_energy(place)[p]).sum());
    let total_mean_lden = lden_energy(&total_mean_e);
    let wall_active: [bool; 6] = std::array::from_fn(|li| {
        let e = layers[li].mean_energy(place);
        lden_energy(&e) >= WALL_ACTIVE_RATIO * total_mean_lden
    });
    let wall_primary: [bool; 6] = std::array::from_fn(|li| {
        let e = layers[li].mean_energy(place);
        lden_energy(&e) >= QUIET_LAYER_RATIO * total_mean_lden
    });
    let prepared = if !exact {
        Some(prepare_retained(
            layers,
            &wall_active,
            2.0 * place.receiver_radius_m() + 50.0,
        ))
    } else {
        None
    };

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
        reduced
            .energy_override
            .as_ref()
            .map(|e| (e, &reduced.complete_walls[..])),
    );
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
    let rest_share = reduced.rest_share_base + quiet_share + unlisted_share;
    rows.truncate(shown);

    score_building_rows(
        &mut rows,
        &displays,
        &reduced.complete_walls,
        &reduced.wall_weights,
        if exact {
            Resolution::CLICK
        } else {
            Resolution::MAP
        },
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
        let ac_total = layers[Layer::Aircraft as usize].receivers[rx].answer_energy();
        let airport_ground: [f64; PERIODS] =
            std::array::from_fn(|p| (ac_total[p] - flight_energy[rx][p]).max(0.0));
        for (dst, &val) in kinds_avg[..FLIGHT_KINDS].iter_mut().zip(&flight_kinds[rx]) {
            *dst += alpha * val;
        }
        kinds_avg[4] += alpha * lden_energy(&airport_ground);
    }

    Ok(FinalPlace {
        percentiles: Some(reduced.percentiles),
        loudness: Some(reduced.loudness),
        rows,
        rest_share: Some(rest_share),
        aircraft_kinds: Some(kinds_avg),
        layers: layer_answers,
    })
}

#[allow(clippy::too_many_arguments)]
fn census_reduce(
    layers: &[PlaceLayer],
    prepared: Option<&[crate::place::walls::PreparedRetained]>,
    wall_active: &[bool; 6],
    wall_primary: &[bool; 6],
    place: &Place,
    receivers: &[Receiver<'_, '_>],
    flight_energy: &[[f64; PERIODS]],
    flight_passes: &[FlightPasses],
    flight_spec_db: [f64; 24],
    attributes: &Attributes,
    cache: &DisplayCache<'_>,
    exact: bool,
    seed: u64,
) -> Result<ReducedBuilding, String> {
    let m = place.receivers.len();
    let walls: Vec<WallFinal> = (0..m)
        .into_par_iter()
        .map(|rx| -> Result<WallFinal, String> {
            let sels: Vec<LayerSelection> = if exact {
                layers
                    .iter()
                    .map(|l| LayerSelection {
                        layer: l.layer,
                        pending: Vec::new(),
                        energy: l.receivers[rx].energy,
                        estimate: l.receivers[rx].estimate,
                        variance: l.receivers[rx].variance,
                        evaluated: l.receivers[rx].evaluated,
                        covered: l.receivers[rx].covered,
                        contributors: l.receivers[rx].contributors.clone(),
                        pieces: Vec::new(),
                        spectrum: l.receivers[rx].spectrum,
                    })
                    .collect()
            } else {
                complete_wall_selections(
                    layers,
                    prepared.expect("prepared"),
                    wall_active,
                    wall_primary,
                    place,
                    &receivers[rx],
                    rx,
                    flight_energy[rx],
                    attributes,
                    seed,
                )?
            };
            finish_wall_from_sels(
                rx,
                &sels,
                flight_energy[rx],
                &flight_passes[rx],
                flight_spec_db,
                cache,
            )
        })
        .collect::<Result<_, _>>()?;

    let mut mean_sone = [0.0; PERIODS];
    let mut nden_sone = 0.0;
    let mut mix = std::array::from_fn(|_| Distribution::empty(Resolution::CLICK.bin_db));
    let mut layer_nden_sum = [0.0; 6];
    let mut layer_heard = [false; 6];
    let mut total_sone_w = 0.0;
    let mut ac_num = 0.0;
    let mut rest_num = 0.0;
    let mut g_num: BTreeMap<u64, f64> = BTreeMap::new();
    let mut g_energy: HashMap<u64, [f64; PERIODS]> = HashMap::new();

    for wf in &walls {
        let alpha = place.receivers[wf.rx].weight;
        let w_sone = alpha * wf.loudness.nden_sone;
        total_sone_w += w_sone;
        nden_sone += w_sone;
        for p in 0..PERIODS {
            mean_sone[p] += alpha * wf.loudness.mean_sone[p];
            mix[p].add_scaled(&wf.distributions[p], alpha);
        }
        for (li, opt) in wf.layer_ndens.iter().enumerate() {
            if let Some(v) = opt {
                layer_heard[li] = true;
                layer_nden_sum[li] += alpha * v;
            }
        }
        ac_num += w_sone * wf.aircraft_share;
        rest_num += w_sone * wf.rest_share;
        for (&k, &s) in &wf.group_shares {
            *g_num.entry(k).or_default() += w_sone * s;
        }
        for (&k, &e) in &wf.group_energies {
            let slot = g_energy.entry(k).or_insert([0.0; PERIODS]);
            for (s, v) in slot.iter_mut().zip(e) {
                *s += alpha * v;
            }
        }
    }
    let norm = |v: f64| {
        if total_sone_w > 0.0 {
            v / total_sone_w
        } else {
            0.0
        }
    };
    let group_shares: HashMap<u64, f64> = g_num.into_iter().map(|(k, v)| (k, norm(v))).collect();
    let layer_ndens: [Option<f64>; 6] =
        std::array::from_fn(|li| layer_heard[li].then_some(layer_nden_sum[li]));
    let wall_weights: HashMap<usize, f64> = walls
        .iter()
        .map(|wf| (wf.rx, place.receivers[wf.rx].weight))
        .collect();
    Ok(ReducedBuilding {
        percentiles: Percentiles::of(&mix),
        loudness: Loudness {
            mean_sone,
            nden_sone,
        },
        layer_ndens,
        group_shares,
        aircraft_share: norm(ac_num),
        rest_share_base: norm(rest_num),
        complete_walls: walls,
        wall_weights,
        energy_override: (!exact).then_some(g_energy),
    })
}

fn finalize_single(
    layers: &[PlaceLayer],
    place: &Place,
    listed_flights: &[LoudFlight],
    flight_energy: [f64; PERIODS],
    flight_passes: &FlightPasses,
    flight_kinds: [f64; FLIGHT_KINDS],
    cache: &DisplayCache<'_>,
) -> Result<FinalPlace, String> {
    let sels: Vec<LayerSelection> = layers
        .iter()
        .map(|l| LayerSelection {
            layer: l.layer,
            pending: Vec::new(),
            energy: l.receivers[0].energy,
            estimate: l.receivers[0].estimate,
            variance: l.receivers[0].variance,
            evaluated: l.receivers[0].evaluated,
            covered: l.receivers[0].covered,
            contributors: l.receivers[0].contributors.clone(),
            pieces: Vec::new(),
            spectrum: l.receivers[0].spectrum,
        })
        .collect();
    let fields = |g: &Group| cache.record(g.display, g.layer);
    let passes = |g: &Group| cache.passes(g);
    let flight_lines = Line::flight_passes(flight_passes);
    let (lines, steady) = click_lines(&sels, &flight_lines, &passes)?;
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
    let sounds = layer_sounds(&sels);
    let place_curves = curves(&sounds, &flight_sound);
    let own_layer_curves = layer_curves(&sounds, &flight_sound);
    let groups: Vec<Group> = sels
        .iter()
        .flat_map(|s| s.contributors.values())
        .map(Contributor::group)
        .collect();
    let pl = place_loudness(
        &groups,
        &sounds,
        (&place_curves, &own_layer_curves),
        &flight_lines,
        &passes,
        Resolution::CLICK,
    )?;
    let mut layer_answers = build_layer_answers(layers, place);
    let (heard, quiet): (Vec<&Contributor>, Vec<&Contributor>) =
        all_contributors(&sels).partition(|c| listed(c));
    let (mut rows, displays) = crate::rows::heard_rows(heard, &fields)?;
    let named: Vec<&Contributor> = rows.iter().flat_map(|r| r.parts.iter()).collect();
    let shares = row_shares(&sels, &named, (&lines, steady), &place_curves);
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
        layer.nden_sone = pl
            .layers
            .iter()
            .find(|(own, _)| *own == layer.layer)
            .and_then(|(_, n)| *n);
    }
    let ac_ans = sels[Layer::Aircraft as usize].answer_energy();
    let airport_ground: [f64; PERIODS] =
        std::array::from_fn(|p| (ac_ans[p] - flight_energy[p]).max(0.0));
    let [a, j, pr, h] = flight_kinds;
    Ok(FinalPlace {
        percentiles: Some(Percentiles::of(&pl.distributions)),
        loudness: Some(pl.place),
        rows,
        rest_share: Some(rest_share),
        aircraft_kinds: Some([a, j, pr, h, lden_energy(&airport_ground)]),
        layers: layer_answers,
    })
}
