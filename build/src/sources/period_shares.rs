//! Road traffic by period from admitted counts; otherwise the global period model.
use crate::source_tables::SourceTables;
use physics::bands::PERIODS;

/// Road groups: motorways and trunks with their links; primary roads and links; other roads.
pub(crate) const GROUPS: usize = 3;

/// Shares where nothing is measured, light and heavy alike: between the counted temperate pattern
/// (US, Japan, Germany, the Netherlands, Britain: 0.75-0.81 by day, 0.09-0.15 in the evening,
/// 0.07-0.13 at night) and the late ones (Spain 0.68/0.19/0.13, Thailand 0.63/0.18/0.19).
pub(crate) const DEFAULT_PERIOD_SHARES: [[f64; PERIODS]; GROUPS] =
    [[0.65, 0.20, 0.15], [0.70, 0.18, 0.12], [0.70, 0.18, 0.12]];

/// The group of a road class index (see `CLASS_NAMES`).
pub(crate) fn road_group(class_index: usize) -> usize {
    match class_index {
        0 | 1 | 10 | 11 => 0,
        2 | 12 => 1,
        _ => 2,
    }
}

/// The day/evening/night shares of a road's daily traffic in a country: of its light vehicles and
/// motorcycles, or (`heavy`) of its medium and heavy vehicles.
pub(crate) fn period_shares(
    tables: &SourceTables,
    country_iso: u16,
    class_index: usize,
    heavy: bool,
) -> [f64; PERIODS] {
    let iso = country_iso.to_le_bytes();
    let group = road_group(class_index);
    tables
        .period_shares
        .get(iso)
        .map_or(DEFAULT_PERIOD_SHARES[group], |shares| {
            shares[group][usize::from(heavy)]
        })
}

#[cfg(test)]
#[path = "period_shares_tests.rs"]
mod tests;
