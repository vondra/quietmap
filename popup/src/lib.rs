//! Progressive noise answers, source selection and shared loudness physics at a click.
//!
//! The popup: the ring loop over whole tile files, the selection by upper bounds and the streamed
//! answer.
//!
//! For visitors, down to this code: the About page Noise at a point
//! (`frontend/src/about/noise-at-a-point.md`).
//!
//! Map: [`answer`] (a click from start to end) runs the ring loop of `place` (the place clicked:
//! one outdoor receiver or a building's façades, ring by ring) over [`release`] (the opened year
//! and its ring reads), [`scene`] (the ground), [`obstacles`] (walls and buildings, [`building`]
//! the one clicked), [`candidates`] (sources with their bounds), [`selection`] and [`sampling`]
//! (which to evaluate, which to estimate), [`evaluate`] (the full physics of one source) and
//! [`aircraft`] (the flights, the airports' ground, what flies over). The final update adds
//! `lines` (the shown contributors whole, for the map), `rows` (the visitor's list, a row an
//! object), [`percentiles`] and [`distribution`] (how the level spreads over time), [`loudness`]
//! (Nden), `shares` (each row's share of it), `listing` (an opened row's sound path) and
//! [`surroundings`] (the mean of the heatmap out to 200 m); [`update`] holds an update and
//! [`json`] writes it as a line of JSON.

pub mod aircraft;
pub mod answer;
pub mod building;
pub mod candidates;
pub mod distribution;
pub mod evaluate;
pub mod json;
mod lines;
mod listing;
pub mod loudness;
pub mod obstacles;
pub mod percentiles;
mod place;
pub mod release;
mod rows;
pub mod sampling;
pub mod scene;
pub mod selection;
mod shares;
pub mod surroundings;
pub mod update;
