//! The building a click stands in. Its level is the mean of its exposed façades
//! (`place.rs`), without indoor attenuation; at a façade the own building still screens what
//! stands behind it, its footprint does not count for the reflection bonus (CNOSSOS-EU 2.8), and
//! a home's own statistical outdoor plant (`residential_house`, `residential_multi`, `default`)
//! leaves its own façade's level.

use crate::candidates::SourceAttribute;
use crate::obstacles::{Footprint, Scene};

/// Where a building click is answered.
#[derive(Clone, Copy, Debug)]
pub struct Facade {
    /// Click metres, 0.1 m in front of the façade.
    pub position: [f64; 2],
    pub outward_bearing_deg: f64,
    /// Canonical index among the building's exposed receivers.
    pub index: usize,
    pub altitude_m: f64,
    pub reflection_db: f64,
}

/// The building a click stands in.
#[derive(Clone, Copy, Debug)]
pub struct BuildingClick {
    pub footprint_id: u64,
    pub height_m: f64,
    /// Exposed façade receivers of the building (0: not assessed).
    pub receivers: usize,
}

/// Whether `source` at `point` (click metres) is the receiving home `footprint`'s own statistical
/// outdoor plant and should leave that home's own façade level.
///
/// Ownership is resolved against the currently loaded exteriors of `footprint.id` via
/// [`Scene::footprint_owns_point`]: a single-part home matches by id alone (so concave or courtyard
/// centroids drop), while a multi-part record assigns each point to its containing part (solid
/// interior, then courtyard ring, else nearest exterior for slightly shifted centroids).
pub fn is_own_home_plant(
    footprint: &Footprint,
    source: &SourceAttribute,
    point: [f64; 2],
    obstacles: &Scene<'_>,
) -> bool {
    source.home_plant
        && source.footprint_id == footprint.id
        && obstacles.footprint_owns_point(footprint, point)
}
