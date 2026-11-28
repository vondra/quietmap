//! Prepared z12 tiles: numbering and coordinates ([`geo`]), the z9 squares and their files, one a
//! square and kind ([`square`]: read and write), and one module per kind with its tile format,
//! writer and reader ([`terrain`], [`terrain_fine`], [`obstacles`], [`sources`], [`aircraft`],
//! [`aircraft_rolls`]); [`aircraft_tracks`] holds the year's flights as the map draws them.
//!
//! For visitors, down to this code: the About page Data preparation, The files
//! (`frontend/src/about/data-preparation.md`).

pub mod aircraft;
pub mod aircraft_events;
pub mod aircraft_rolls;
pub mod aircraft_tracks;
pub mod geo;
pub mod hm3;
mod little_endian;
pub mod obstacles;
pub mod pmtiles;
mod rate;
pub mod sources;
pub mod square;
pub mod terrain;
pub mod terrain_fine;
pub mod unmodelled;

/// The kinds of tiles, one file a square and kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Terrain,
    /// The 1/6" heights where a national model has them, read near a ray's ends.
    TerrainFine,
    Obstacles,
    Sources,
    Aircraft,
    /// The same format with boxes of a coarser rule, read for tiles beyond 3 km of the click and for
    /// the flights' lambda everywhere.
    AircraftFar,
    /// What flies over each cell: flights a day above 50, 60 and 70 dB.
    AircraftEvents,
    /// The runways' take-off and landing rolls that start in each tile.
    AircraftRolls,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Terrain => "terrain",
            Kind::TerrainFine => "terrain-fine",
            Kind::Obstacles => "obstacles",
            Kind::Sources => "sources",
            Kind::Aircraft => "aircraft",
            Kind::AircraftFar => "aircraft-far",
            Kind::AircraftEvents => "aircraft-events",
            Kind::AircraftRolls => "aircraft-rolls",
        }
    }
}

/// Written last by a builder: only a year root holding it is served, and only there does an
/// absent square file or tile mean "empty". Its JSON binds the layout, manifest hash and cutoff;
/// another layout would read as empty, so a reader refuses it.
pub const COMPLETION_MARKER: &str = "complete";
/// The year-root layout recorded in the completion marker.
pub const LAYOUT: &str = "qmsq1";

mod completion;
pub use completion::{
    check_year_complete, manifest_hash, mark_year_complete, year_completion_note,
};

/// A tile whose bytes do not follow its kind's format: the click fails, never answers quieter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatError(pub &'static str);

impl std::fmt::Display for FormatError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for FormatError {}
