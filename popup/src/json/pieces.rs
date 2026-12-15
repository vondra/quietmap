//! An opened row's pieces as JSON, each ray by ray, and how the asked source arrives.

use super::{
    CENTIMETRE_PER_DEGREE, DECIMETRE_PER_DEGREE, facade_receiver, hex_id, lat_lon, lden,
    path_account, periods, tenth,
};
use crate::listing::{Arrival, EvaluatedPiece};
use crate::update::Update;
use serde_json::{Map, Value, json};

/// One piece of an opened row: where it lies, what it emits and delivers, every ray it was summed
/// over with its terms (and, asked alone, the ground and walls under each), and its sound path.
pub(super) fn piece_json(
    update: &Update,
    piece: &EvaluatedPiece,
    piece_reflection_db: f64,
) -> Value {
    let ends: Vec<[f64; 2]> = piece
        .candidate
        .ends_m
        .iter()
        .take(if piece.candidate.line { 2 } else { 1 })
        .map(|&end| lat_lon(&update.frame, end, CENTIMETRE_PER_DEGREE))
        .collect();
    let mut received = Map::new();
    periods(&mut received, &piece.energy);
    let mut emission = Map::new();
    periods(&mut emission, &piece.emission);
    let trace = piece.trace.as_ref().map(|trace| {
        json!({
            "receiver_altitude_m": tenth(trace.receiver_altitude_m),
            "ray": trace.ray_m.map(|end| lat_lon(&update.frame, end, DECIMETRE_PER_DEGREE)),
        })
    });
    let candidate = &piece.candidate;
    let metadata =
        (update.display_record)(candidate.display, candidate.layer).unwrap_or(Value::Null);
    json!({
        "metadata": metadata,
        "trace": trace,
        "source_type": candidate.layer.name(),
        "id": hex_id(candidate.group_key),
        "ends": ends,
        "distance_m": tenth(candidate.distance_m),
        // Every ray the piece was summed over: [lat, lon] it leaves from, the in-plane angle
        // it stands for (rad, 0 for a point), the Lden it delivers and its terms (dB: ground
        // and screening calm and bent, screening alone calm and bent, air; slant m; tree
        // crowns calm and bent, dB).
        "rays": piece.rays.iter().map(|ray| {
            let [lat, lon] = lat_lon(&update.frame, ray.from_m, DECIMETRE_PER_DEGREE);
            let t = &ray.terms;
            let terms = json!([
                tenth(t.boundary_db[0]), tenth(t.boundary_db[1]),
                tenth(t.without_ground_db[0]), tenth(t.without_ground_db[1]),
                tenth(t.air_db), t.slant_m.round(),
                tenth(t.foliage_db[0]), tenth(t.foliage_db[1]),
            ]);
            let mut listed = json!([lat, lon, (ray.angle_rad * 1e6).round() / 1e6,
                lden(&ray.energy), terms]);
            // The asked piece's rays: the ground (distance from the source m, altitude m, G),
            // the source's altitude and the walls (distance m, height m, a building's) under each.
            if let Some(profile) = &ray.profile {
                listed.as_array_mut().expect("an array").push(json!({
                    "ground": profile.ground.iter().map(|[distance, altitude, g]| {
                        json!([tenth(*distance), tenth(*altitude), (g * 100.0).round() / 100.0])
                    }).collect::<Vec<_>>(),
                    "source_altitude_m": tenth(profile.source_altitude_m),
                    "walls": profile.walls.iter().map(|(distance, height, building)| {
                        json!([tenth(*distance), tenth(*height), building])
                    }).collect::<Vec<_>>(),
                }));
            }
            listed
        }).collect::<Vec<_>>(),
        "received": received,
        "path": path_account(&piece.path, &piece.energy, piece_reflection_db),
        "emission": emission,
    })
}

/// How the asked source's sound arrives in calm air: the share of its energy whose rays see the
/// point, bend over a building or wall, or over terrain, and what the screening takes of each.
pub(super) fn arrival_json(update: &Update, arrival: &Arrival) -> Value {
    let calm: f64 = arrival.edges.iter().map(|edge| edge[2]).sum();
    let mut arrival_json = json!({
        "pieces": arrival.pieces,
        "edges": crate::listing::EDGES
            .iter()
            .zip(&arrival.edges)
            .filter(|(_, edge)| edge[2] > 0.0)
            .map(|(name, edge)| json!({
                "edge": name,
                "share": edge[2] / calm,
                "screening_db": (100.0 * (edge[1] / edge[0]).log10()).round() / 10.0,
            }))
            .collect::<Vec<_>>(),
    });
    if let Some(facade) = &arrival.facade {
        arrival_json["facade"] = facade_receiver(&update.frame, facade);
    }
    arrival_json
}
