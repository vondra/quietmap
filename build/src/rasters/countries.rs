//! The year's country polygons on a node window: the country whose land holds each node centre.
use crate::osm::region_input::RegionFile;
use std::{collections::BTreeMap, path::Path};
use tiles::terrain::{NODES_PER_DEGREE, Window};

/// One country's rings (outer rings and holes alike) in degrees, with their bounds.
struct Country {
    code: String,
    rings: Vec<Vec<[f64; 2]>>,
    bounds: [f64; 4],
}

/// Countries in code order; a node's label is its country's index plus one, 0 at sea and on
/// disputed land (flagged disputed, with or without a claimant's code), which belong to no country.
#[derive(Default)]
pub struct Countries {
    countries: Vec<Country>,
}

impl Countries {
    pub fn read(path: &Path) -> Result<Self, String> {
        let file: RegionFile = serde_json::from_slice(
            &std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?,
        )
        .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut rings = BTreeMap::<String, Vec<Vec<[f64; 2]>>>::new();
        for region in file.regions {
            if let Some(code) = region.country.filter(|_| !region.disputed) {
                rings
                    .entry(code)
                    .or_default()
                    .extend(region.polygons.into_iter().flatten());
            }
        }
        Ok(Self::new(rings))
    }

    pub(super) fn new(rings: BTreeMap<String, Vec<Vec<[f64; 2]>>>) -> Self {
        let countries = rings
            .into_iter()
            .map(|(code, rings)| {
                let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
                for &[longitude, latitude] in rings.iter().flatten() {
                    bounds = [
                        bounds[0].min(longitude),
                        bounds[1].min(latitude),
                        bounds[2].max(longitude),
                        bounds[3].max(latitude),
                    ];
                }
                Country {
                    code,
                    rings,
                    bounds,
                }
            })
            .collect();
        Self { countries }
    }

    /// The label of a region's country; `None` for a region without a polygon, such as the world.
    pub fn label(&self, region: &str) -> Option<u16> {
        self.countries
            .iter()
            .position(|country| country.code == region)
            .map(|index| index as u16 + 1)
    }

    /// Each node's label, by even-odd crossings of its row: a node holds a country's label when it
    /// lies on or right of an odd crossing, so a row on a vertex counts each edge once.
    pub fn labels(&self, window: Window) -> Vec<u16> {
        let (rows, columns) = (window.rows as usize, window.columns as usize);
        let density = f64::from(NODES_PER_DEGREE);
        let [west, south, east, north] = super::warp::bounds(window);
        let mut labels = vec![0; rows * columns];
        let mut crossings = vec![Vec::new(); rows];
        for (index, country) in self.countries.iter().enumerate() {
            // Polygons stop at ±180°; a window past the antimeridian reads their copies 360° away.
            for shift in [-360.0, 0.0, 360.0] {
                let [left, bottom, right, top] = country.bounds;
                if bottom > north || top < south || left + shift > east || right + shift < west {
                    continue;
                }
                for ring in &country.rings {
                    for (vertex, &start) in ring.iter().enumerate() {
                        let end = ring[(vertex + 1) % ring.len()];
                        // From the lower end, so a vertex on a node row crosses it at its own
                        // longitude whichever way its ring runs.
                        let ([x0, y0], [x1, y1]) = if start[1] <= end[1] {
                            (start, end)
                        } else {
                            (end, start)
                        };
                        // The rows whose node latitude lies in [y0, y1) of this edge.
                        let first =
                            (f64::from(window.north_node) - y1 * density).floor() as i64 + 1;
                        let last = (f64::from(window.north_node) - y0 * density).floor() as i64;
                        for row in first.max(0)..=last.min(rows as i64 - 1) {
                            let latitude = (f64::from(window.north_node) - row as f64) / density;
                            let longitude = x0 + (latitude - y0) * (x1 - x0) / (y1 - y0) + shift;
                            crossings[row as usize]
                                .push(longitude * density - f64::from(window.west_node));
                        }
                    }
                }
            }
            for (row, line) in crossings.iter_mut().enumerate() {
                line.sort_by(f64::total_cmp);
                for pair in line.chunks_exact(2) {
                    let [from, to] =
                        [pair[0], pair[1]].map(|x| x.ceil().clamp(0.0, columns as f64));
                    labels[row * columns + from as usize..row * columns + to as usize]
                        .fill(index as u16 + 1);
                }
                line.clear();
            }
        }
        labels
    }
}

#[cfg(test)]
#[path = "countries_tests.rs"]
mod tests;
