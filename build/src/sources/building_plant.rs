//! Outdoor plant runs by climate; the year tables supply household stocks and cooled floor shares.
use crate::climate::DegreeDays;
use crate::source_tables::{Plant, SourceTables};
use physics::emission::settlement::PlantUse;

// EN 14825 heating degree days and measured compressor hours; operating sound powers and hours.
const HEATING_DEGREE_DAYS_PER_RUNNING: f64 = 5_370.0;
const HEATING_RUNNING_MAX: f64 = 0.9;
const HEAT_PUMP_LW_DBA: f64 = 60.0;
const COOLING_HOURS_MAX: f64 = 6.0;
const COOLING_DEGREE_DAYS: f64 = 1_300.0;
const COOLING_SHAPE: [f64; 3] = [1.1, 1.5, 0.6];
const SPLIT_LW_DBA: f64 = 62.0;
const CENTRAL_LW_DBA: f64 = 68.0;

// HRE D3.2: US hot-climate saturation, also reached by Cyprus and Malta.
pub fn cooled_service_share(tables: &SourceTables, country_iso: u16) -> f64 {
    tables
        .service_cooling
        .get(country_iso.to_le_bytes())
        .copied()
        .unwrap_or(0.847)
}

fn country_plant(tables: &SourceTables, country_iso: u16) -> Plant {
    tables
        .plants
        .get(country_iso.to_le_bytes())
        .copied()
        .unwrap_or_default()
}

/// The outdoor units of one dwelling in `country_iso` (ISO 3166 alpha-2, little-endian) under
/// `climate`'s degree days: heating, cooling by split or window units, cooling by central units.
pub fn dwelling_plant(
    tables: &SourceTables,
    country_iso: u16,
    climate: DegreeDays,
) -> [PlantUse; 3] {
    let plant = country_plant(tables, country_iso);
    let heating = (climate.heating / HEATING_DEGREE_DAYS_PER_RUNNING).min(HEATING_RUNNING_MAX);
    let hours = plant.cooling_hours.unwrap_or_else(|| {
        COOLING_HOURS_MAX * (1.0 - (-climate.cooling / COOLING_DEGREE_DAYS).exp())
    });
    let cooling = COOLING_SHAPE.map(|shape| (hours / 24.0 * shape).min(1.0));
    [
        PlantUse {
            units_per_dwelling: plant.heating_units,
            running: [heating; 3],
            lw_dba: HEAT_PUMP_LW_DBA,
        },
        PlantUse {
            units_per_dwelling: plant.cooling_units * (1.0 - plant.central_share),
            running: cooling,
            lw_dba: SPLIT_LW_DBA,
        },
        PlantUse {
            units_per_dwelling: plant.cooling_units * plant.central_share,
            running: cooling,
            lw_dba: CENTRAL_LW_DBA,
        },
    ]
}

#[cfg(test)]
#[path = "building_plant_tests.rs"]
mod tests;
