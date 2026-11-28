//! Partial and final answer reduction for a place: exact single-receiver reduction outdoors, full
//! census under `--exact` or `<= 8` receivers, and stratified paired-difference estimation above.

use crate::aircraft::FlightPasses;
use crate::aircraft::boxes::FLIGHT_KINDS;
use crate::aircraft::flights::LoudFlight;
use crate::candidates::Attributes;
use crate::distribution::Distribution;
use crate::evaluate::Receiver;
use crate::loudness::Loudness;
use crate::percentiles::{Group, Percentiles, Resolution};
use crate::place::Place;
use crate::place::complete_wall::complete_wall_selections;
use crate::place::io::DisplayCache;
use crate::place::outdoor::finalize_single;
use crate::place::pilot::{ReducedBuilding, WallFinal, finish_wall};
use crate::place::rows::{merge_contributors, score_building_rows};
use crate::place::select::{PlaceLayer, QUIET_LAYER_RATIO};
use crate::place::stratify::stratified_estimate;
use crate::place::stratify_plan::{PERIMETER_STRATA, ROUND_ONE_PICKS_PER_STRATUM};
use crate::place::walls::{WALL_ACTIVE_RATIO, prepare_retained};
use crate::rows::Row;
use crate::selection::LayerSelection;
use crate::update::{
    CONTRIBUTORS_SHOWN, Contributor, LayerAnswer, listed, ranked_contributors, set_unlisted,
};
use physics::bands::{PERIODS, lden_energy};
use physics::doc29::atmosphere::place_rates_db_per_m;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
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
        reduced.energy_override.as_ref().map(|energies| {
            (
                energies,
                &reduced.complete_walls[..],
                &reduced.pilot_contributors[..],
            )
        }),
    );
    let assigned_group_share: f64 = merged.iter().filter_map(|c| c.share).sum();
    let total_group_share: f64 = reduced.group_shares.values().sum();
    let orphan_share = (total_group_share - assigned_group_share).max(0.0);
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
    let mean_flight_energy: [f64; PERIODS] = std::array::from_fn(|period| {
        place
            .receivers
            .iter()
            .enumerate()
            .map(|(rx, r)| r.weight * flight_energy[rx][period])
            .sum()
    });
    let ac_mean_total = layers[Layer::Aircraft as usize].mean_energy(place);
    let airport_ground_mean: [f64; PERIODS] =
        std::array::from_fn(|period| (ac_mean_total[period] - mean_flight_energy[period]).max(0.0));
    for (rx, pr) in place.receivers.iter().enumerate() {
        let alpha = pr.weight;
        for (dst, &val) in kinds_avg[..FLIGHT_KINDS].iter_mut().zip(&flight_kinds[rx]) {
            *dst += alpha * val;
        }
    }
    kinds_avg[4] = lden_energy(&airport_ground_mean);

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
            let selections: Vec<LayerSelection> = if exact {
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
                    None,
                )?
            };
            finish_wall(
                rx,
                &selections,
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
    let mut total_sone_weight = 0.0;
    let mut aircraft_amount = 0.0;
    let mut rest_amount = 0.0;
    let mut group_amounts: BTreeMap<u64, f64> = BTreeMap::new();
    let mut group_energies: HashMap<u64, [f64; PERIODS]> = HashMap::new();

    for wall in &walls {
        let alpha = place.receivers[wall.rx].weight;
        let weighted_sone = alpha * wall.loudness.nden_sone;
        total_sone_weight += weighted_sone;
        nden_sone += weighted_sone;
        for period in 0..PERIODS {
            mean_sone[period] += alpha * wall.loudness.mean_sone[period];
            mix[period].add_scaled(&wall.distributions[period], alpha);
        }
        for (layer_idx, opt) in wall.layer_ndens.iter().enumerate() {
            if let Some(value) = opt {
                layer_heard[layer_idx] = true;
                layer_nden_sum[layer_idx] += alpha * value;
            }
        }
        aircraft_amount += weighted_sone * wall.aircraft_share;
        rest_amount += weighted_sone * wall.rest_share;
        for (&key, &share) in &wall.group_shares {
            *group_amounts.entry(key).or_default() += weighted_sone * share;
        }
        for (&key, &energy) in &wall.group_energies {
            let slot = group_energies.entry(key).or_insert([0.0; PERIODS]);
            for (sum, val) in slot.iter_mut().zip(energy) {
                *sum += alpha * val;
            }
        }
    }
    let normalise = |value: f64| {
        if total_sone_weight > 0.0 {
            value / total_sone_weight
        } else {
            0.0
        }
    };
    let group_shares: HashMap<u64, f64> = group_amounts
        .into_iter()
        .map(|(key, value)| (key, normalise(value)))
        .collect();
    let layer_ndens: [Option<f64>; 6] = std::array::from_fn(|layer_idx| {
        layer_heard[layer_idx].then_some(layer_nden_sum[layer_idx])
    });
    let wall_weights: HashMap<usize, f64> = walls
        .iter()
        .map(|wall| (wall.rx, place.receivers[wall.rx].weight))
        .collect();
    Ok(ReducedBuilding {
        percentiles: Percentiles::of(&mix),
        loudness: Loudness {
            mean_sone,
            nden_sone,
        },
        layer_ndens,
        group_shares,
        aircraft_share: normalise(aircraft_amount),
        rest_share_base: normalise(rest_amount),
        complete_walls: walls,
        pilot_contributors: Vec::new(),
        wall_weights,
        energy_override: (!exact).then_some(group_energies),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::percentiles::tests::contributor;

    /// Defect 5: a contributor present in `group_shares` only from an unselected wall's pilot must
    /// either appear in `merged` (via `pilot_contributors`) or fold into `orphan_share` so
    /// `rows + aircraft + rest == 1.0`.
    #[test]
    fn pilot_only_contributor_never_leaves_share_sum_under_one() {
        let mut group_shares = HashMap::new();
        group_shares.insert(1, 0.70);
        group_shares.insert(2, 0.10); // pilot-only key absent from layers and complete_walls
        let aircraft_share = 0.15;
        let rest_share_base = 0.05;

        // Without pilot_contributors metadata, orphan_share recovers the 0.10 into rest.
        let mut seen = contributor(1, Layer::Road, 65.0, 20.0);
        seen.share = Some(0.70);
        let merged_without = [seen.clone()];
        let assigned: f64 = merged_without.iter().filter_map(|c| c.share).sum();
        let total_group: f64 = group_shares.values().sum();
        let orphan = (total_group - assigned).max(0.0);
        let sum = assigned + aircraft_share + rest_share_base + orphan;
        assert!((sum - 1.0).abs() < 1e-12, "share sum={sum}");
        assert!((orphan - 0.10).abs() < 1e-12);

        // With pilot_contributors metadata passed to merge_contributors, key 2 stays listed.
        let pilot_only = contributor(2, Layer::Road, 55.0, 30.0);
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
        let energies = HashMap::from([(2u64, pilot_only.energy)]);
        let merged = merge_contributors(
            &layers,
            &place,
            Some(&group_shares),
            Some((&energies, &[], &[pilot_only])),
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].group_key, 2);
        assert_eq!(merged[0].share, Some(0.10));
    }
}
