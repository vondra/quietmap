//! The building a click stands in. Its level is the mean of its exposed façades
//! (`place.rs`), without indoor attenuation; at a façade the own building still screens what
//! stands behind it, its footprint does not count for the reflection bonus (CNOSSOS-EU 2.8), and
//! a home's own statistical outdoor plant (`residential_house`, `residential_multi`, `default`)
//! leaves its own façade's level.

use crate::candidates::SourceAttribute;
use crate::obstacles::{Footprint, Scene};
use physics::bands::{PERIODS, lden_energy};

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

/// A façade receiver with its own level per period (linear energy).
#[derive(Clone, Copy, Debug)]
pub struct ExposedFacade {
    pub facade: Facade,
    pub energy: [f64; PERIODS],
}

/// The most and the least exposed of a building's completely evaluated façade receivers by Lden:
/// the END assesses a dwelling at its most exposed façade, studies also at its quiet side.
#[derive(Clone, Copy, Debug)]
pub struct FacadeExposure {
    pub most: ExposedFacade,
    pub least: ExposedFacade,
}

impl FacadeExposure {
    /// The extremes of `receivers`, the first in their order on a tie (none without a receiver).
    pub fn of(receivers: &[ExposedFacade]) -> Option<Self> {
        let levels = receivers
            .iter()
            .map(|receiver| lden_energy(&receiver.energy));
        let (most, least) = loudest_and_quietest(levels.enumerate())?;
        Some(Self {
            most: receivers[most],
            least: receivers[least],
        })
    }
}

/// The keys of the first loudest and the first quietest of `levels`, `(key, Lden energy)`.
pub(crate) fn loudest_and_quietest(
    levels: impl IntoIterator<Item = (usize, f64)>,
) -> Option<(usize, usize)> {
    let mut levels = levels.into_iter();
    let first = levels.next()?;
    let (most, least) = levels.fold((first, first), |(most, least), item| {
        (
            if item.1 > most.1 { item } else { most },
            if item.1 < least.1 { item } else { least },
        )
    });
    Some((most.0, least.0))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Ties go to the first in order: the façade extremes repeat for the same walls.
    #[test]
    fn loudest_and_quietest_keep_the_first_on_a_tie() {
        let levels = [(4, 1.0), (5, 3.0), (6, 3.0), (7, 1.0)];
        assert_eq!(loudest_and_quietest(levels), Some((5, 4)));
        assert_eq!(loudest_and_quietest([]), None);
    }
}
