//! Paint each heatmap square's per-layer and total loudness using the popup's physics.
//!
//! Map: [`square`] (a square's neighbourhood read once, its sources indexed by place and reach),
//! [`exact`] (the points and the exact evaluation of (point, source) pairs, here or on a card),
//! [`hum`] (the quiet hum as the popup estimates it, at points about 400 m apart), [`paint`] (the
//! square's pixels in blocks, as dev1 painted them; a pass's points, `points`; the buildings,
//! `buildings`; the flights, `flights`), [`etalon`] (every outdoor pixel as the popup answers it,
//! the painter's reference),
//! [`hm3`] and [`pack`] (the map's tiles).
//!
//! For visitors, down to this code: the About page The noise map
//! (`frontend/src/about/the-noise-map.md`).

mod block_samples;
mod blocks;
mod buildings;
mod corner_sources;
pub mod etalon;
pub mod exact;
pub mod flight_boxes;
mod flight_directions;
pub mod flight_spectra;
mod flight_streams;
pub mod flights;
mod free_field;
pub mod hm3;
mod hm3_square;
pub mod hum;
mod hum_samples;
pub mod inputs;
mod lattice_blend;
pub mod levels;
mod loudest;
pub mod merge;
mod needed_lattice;
pub mod pack;
pub mod paint;
mod passes;
mod points;
mod pyramid;
mod quiet;
mod quiet_corners;
mod quiet_samples;
mod region;
pub mod sone;
mod sone_fold;
pub mod square;
mod traced;
mod transfers;
mod visible;
pub mod year;
