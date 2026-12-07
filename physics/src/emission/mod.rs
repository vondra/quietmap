//! Emission models, evaluated when tiles are built: [`road`] (CNOSSOS-EU road traffic), [`rail`]
//! (railways, trams and level-crossing horns), [`airport`] (aircraft and vehicles on runways and
//! taxiways), and the point and area sources stated as a
//! [`spectrum::SoundPower`]: [`industrial`] (sites, solar farms, substations), [`wind`]
//! (turbines), [`settlement`] (buildings), [`plant`] (shops', offices' and restaurants' plant in
//! its hours), [`people`] (the people outside bars and restaurants), [`leisure`] (open-air
//! leisure), [`shooting`] (civilian and military ranges by their shots) and [`ships`] (AIS
//! vessel-density cells).

pub mod airport;
pub mod industrial;
pub mod leisure;
pub mod people;
pub mod plant;
pub mod rail;
pub mod road;
pub mod road_surface;
pub mod settlement;
pub mod ships;
pub mod shooting;
pub mod spectrum;
pub mod wind;

/// Evening and night of a day-only source (solar inverters, shooting): dev4's -50 dB, silent in
/// effect.
pub const DAY_ONLY_OFFSET_DB: f64 = -50.0;
