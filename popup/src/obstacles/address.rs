//! The building a place answers for: the one it stands in, and for a house-number search result
//! standing outdoors the building whose outline passes nearest within a metre.

use super::footprint_parts::{cmp_part_canonical, ring_distance_sq, segment_distance_sq};
use super::{Footprint, Scene, cell_of};
use std::cmp::Ordering;
use tiles::obstacles::EnvelopeClass;

/// How far outside its building's outline a house-number result still opens it. Of 553 results
/// sampled in 22 cities, 136 stood in no building; 48 of those lie within 1 m of an outline (33
/// exactly on it, an address mapped as a vertex of its building), 70 within 5 m. Farther out the
/// number stands at the street or its building is missing, and the nearest wall is often a
/// neighbour's.
const ADDRESS_REACH_M: f64 = 1.0;

/// An enclosed building's outline edge within [`ADDRESS_REACH_M`] of an address.
#[derive(Clone, Copy)]
struct Beside {
    distance_sq: f64,
    height_m: f64,
    footprint_id: u64,
    envelope: EnvelopeClass,
}

impl Beside {
    /// The nearest first: an address is mapped at its own building, whatever stands taller beside
    /// it. Equal distances (a wall or vertex two buildings share) go as overlapping footprints
    /// do: to the taller, then the smaller id.
    fn order(&self, other: &Self) -> Ordering {
        (self.distance_sq.total_cmp(&other.distance_sq))
            .then_with(|| other.height_m.total_cmp(&self.height_m))
            .then_with(|| self.footprint_id.cmp(&other.footprint_id))
    }
}

impl Scene<'_> {
    /// The enclosed building a place at `point` (click metres) answers for: the one it stands in
    /// ([`Scene::enclosing_building`]); for a house-number result (`address`) standing outdoors,
    /// the one whose outline passes nearest within `ADDRESS_REACH_M`, of a record of several
    /// buildings the one nearest the point. A free click outdoors stays outdoors.
    pub fn building_of_place(
        &self,
        point: [f64; 2],
        address: bool,
    ) -> Result<Option<Footprint>, String> {
        let enclosing = self.enclosing_building(point)?;
        if enclosing.is_some() || !address {
            return Ok(enclosing);
        }
        let Some(beside) = self.nearest_outline_within_reach(point)? else {
            return Ok(None);
        };
        let distance = |part: &Footprint| {
            (part.rings.iter())
                .map(|ring| ring_distance_sq(ring, point))
                .fold(f64::INFINITY, f64::min)
        };
        let parts = self.building_parts(beside.footprint_id).into_vec();
        let nearest = parts.into_iter().min_by(|a, b| {
            (distance(a).total_cmp(&distance(b))).then_with(|| cmp_part_canonical(a, b))
        });
        // Only courtyards of the record loaded: no façade is known, as for a stray courtyard.
        Ok(Some(nearest.unwrap_or(Footprint {
            id: beside.footprint_id,
            height_m: beside.height_m,
            envelope: beside.envelope,
            rings: Vec::new(),
        })))
    }

    /// The enclosed building outline edge nearest `point` (click metres) within
    /// [`ADDRESS_REACH_M`]: every edge listed in the cells that reach covers, as an edge is listed
    /// in every cell it passes.
    fn nearest_outline_within_reach(&self, point: [f64; 2]) -> Result<Option<Beside>, String> {
        let centre = self.lattice.steps(point);
        let reach = [0, 1].map(|axis| ADDRESS_REACH_M / self.lattice.metres_per_step[axis]);
        let first = cell_of([centre[0] - reach[0], centre[1] - reach[1]]);
        let last = cell_of([centre[0] + reach[0], centre[1] + reach[1]]);
        let mut nearest: Option<Beside> = None;
        for row in first[1]..=last[1] {
            for column in first[0]..=last[0] {
                let Some((tile, index)) = self.tile_at([column, row])? else {
                    continue;
                };
                for run in tile.obstacles.cell_runs(index) {
                    let record = tile.obstacles.outline(run.outline as usize);
                    if !record.kind.is_building() || !record.envelope.is_enclosed() {
                        continue;
                    }
                    let first_vertex = record.first_vertex + usize::from(run.first_edge);
                    for vertex in first_vertex..first_vertex + usize::from(run.edge_count) {
                        let [a, b] =
                            [vertex, vertex + 1].map(|v| self.lattice.metres(tile.vertex(v)));
                        let beside = Beside {
                            distance_sq: segment_distance_sq(a, b, point),
                            height_m: record.height_m,
                            footprint_id: record.footprint_id,
                            envelope: record.envelope,
                        };
                        if beside.distance_sq <= ADDRESS_REACH_M * ADDRESS_REACH_M
                            && nearest.is_none_or(|kept| beside.order(&kept).is_lt())
                        {
                            nearest = Some(beside);
                        }
                    }
                }
            }
        }
        Ok(nearest)
    }
}
