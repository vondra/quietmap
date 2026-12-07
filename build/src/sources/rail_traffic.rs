//! Preserve measured and missing-day trains separately through run medians, country scaling and period allocation.
use super::runs::{RunRow, length_weighted_median, run_groups};
use super::tent::Tier;
use crate::dev4::{Table, z30_corner_mercator_m};
use crate::railways::encode::{
    MATCHING_GLOBAL_SECTION, MATCHING_PASSENGER_ROUTE, MATCHING_SHARED_BY_TRACKS,
};
use crate::railways::merge::STATUS_ESTIMATED;
use crate::source_tables::{SourceTables, TrainScales};
use arrow_array::cast::AsArray;
use arrow_array::types::{Float64Type, Int32Type, UInt8Type, UInt16Type};
use arrow_array::{Array, RecordBatch};
use physics::bands::PERIODS;
use physics::emission::rail::{FreightRegion, RailType};
use tiles::sources::GUESSED_TRAIN_SOURCES;

/// The (freight, passenger) factors of a heavy rail row's guessed counts from its country's
/// `train-scales` row, the freight's at the row's TEN-T tier, the passengers' by whether a
/// passenger route of the map runs on the row's line.
pub(super) fn train_scales(
    model: Option<&TrainScales>,
    kind: RailType,
    sources: [u16; 2],
    tier: Tier,
    on_passenger_route: bool,
) -> [f64; 2] {
    let Some(model) = model.filter(|_| kind == RailType::Rail) else {
        return [1.0, 1.0];
    };
    let guessed = |source: u16| GUESSED_TRAIN_SOURCES.contains(&source);
    let [freight, off_routes] = model.scales;
    let passenger = match model.passenger_on_routes {
        Some(on_routes) if on_passenger_route => on_routes,
        _ => off_routes,
    };
    let weight = model.tier_weights[tier as usize];
    [
        if guessed(sources[0]) {
            freight * weight
        } else {
            1.0
        },
        if guessed(sources[1]) { passenger } else { 1.0 },
    ]
}

pub(super) fn column<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a dyn Array, String> {
    batch
        .column_by_name(name)
        .map(|c| c.as_ref())
        .ok_or_else(|| format!("railways.arrow: no column {name}"))
}

/// One row's trains as dev4 stamped them: passenger and freight per period, the status and source
/// of each, and whether a passenger train route of the map runs on the row's line.
#[derive(Clone, Copy, Default)]
pub(super) struct Trains {
    pub passenger: [f64; PERIODS],
    pub freight: [f64; PERIODS],
    pub missing_calendar_estimate: [[f64; PERIODS]; 2],
    pub status: [u8; 2],
    pub source: [u16; 2],
    pub on_passenger_route: bool,
}

/// Clear guessed freight and normalize its provenance to preparation's estimated-zero convention
/// so downstream provenance never attributes zero suppressed trains to a guessed dataset.
fn clear_guessed_freight(trains: &mut Trains) {
    trains.freight = [0.0; PERIODS];
    trains.missing_calendar_estimate[1] = [0.0; PERIODS];
    trains.status[1] = STATUS_ESTIMATED;
    trains.source[1] = 0;
}

/// Every row's trains as its run carries them, rows in table order: those of the run's
/// length-weighted median row, with guessed freight respecting each row's freight eligibility and
/// each row keeping its own passenger route mark.
pub(super) fn run_trains(table: &Table, takes_freight: &[bool]) -> Result<Vec<Trains>, String> {
    let mut rows = Vec::new();
    let mut trains = Vec::new();
    let mut traffic_modes = Vec::new();
    let mut shared_passengers = Vec::new();
    let mut shared_freight = Vec::new();
    for batch in &table.batches {
        let i32s = |name| column(batch, name).map(|a| a.as_primitive::<Int32Type>());
        let f64s = |name| column(batch, name).map(|a| a.as_primitive::<Float64Type>());
        let ends = [
            (i32s("start_gx")?, i32s("start_gy")?),
            (i32s("end_gx")?, i32s("end_gy")?),
        ];
        let u8s = |name| column(batch, name).map(|a| a.as_primitive::<UInt8Type>());
        let u16s = |name| column(batch, name).map(|a| a.as_primitive::<UInt16Type>());
        let kind = u8s("rail_type")?;
        let traffic_mode = u8s("traffic_mode")?;
        let freight_matching = batch
            .column_by_name("freight_matching")
            .map(|a| a.as_primitive::<UInt8Type>());
        let passenger_matching = u8s("passenger_matching")?;
        let status = [u8s("passenger_status")?, u8s("freight_status")?];
        let source = [u16s("passenger_source_id")?, u16s("freight_source_id")?];
        let passenger = [
            f64s("trains_passenger_day")?,
            f64s("trains_passenger_evening")?,
            f64s("trains_passenger_night")?,
        ];
        let freight = [
            f64s("trains_freight_day")?,
            f64s("trains_freight_evening")?,
            f64s("trains_freight_night")?,
        ];
        for row in 0..batch.num_rows() {
            let ends = ends.map(|(x, y)| (x.value(row), y.value(row)));
            let [a, b] = ends.map(|(x, y)| z30_corner_mercator_m(x, y));
            let row_trains = Trains {
                passenger: passenger.map(|column| column.value(row)),
                freight: freight.map(|column| column.value(row)),
                missing_calendar_estimate: read_missing_calendar_estimate(batch, row)?,
                status: status.map(|column| column.value(row)),
                source: source.map(|column| column.value(row)),
                on_passenger_route: passenger_matching.value(row) & MATCHING_PASSENGER_ROUTE != 0,
            };
            // Rows whose cross-section was already resolved globally keep their own record;
            // every other row joins by rail type alone so uncrossed corridors keep r091 smoothing.
            let global_section =
                freight_matching.is_some_and(|col| (col.value(row) & MATCHING_GLOBAL_SECTION) != 0);
            rows.push(RunRow {
                meets: kind.value(row),
                joins: (!global_section).then_some(kind.value(row)),
                ends,
                length_m: (a[0] - b[0]).hypot(a[1] - b[1]),
                value: row_trains.passenger.iter().chain(&row_trains.freight).sum(),
            });
            trains.push(row_trains);
            traffic_modes.push(traffic_mode.value(row));
            shared_passengers.push(passenger_matching.value(row) & MATCHING_SHARED_BY_TRACKS != 0);
            shared_freight.push(
                freight_matching.is_some_and(|col| col.value(row) & MATCHING_SHARED_BY_TRACKS != 0),
            );
        }
    }
    if takes_freight.len() != trains.len() {
        return Err("railways.arrow: takes_freight length mismatch".into());
    }
    let mut resolved = vec![Trains::default(); trains.len()];
    for mut members in run_groups(&rows) {
        let median = length_weighted_median(
            &mut members,
            |index| rows[index].length_m,
            |index| rows[index].value,
        );
        let mut median_trains = trains[median];
        // A passenger-only (`traffic_mode == 1`) median carrying a legacy guessed freight proxy
        // (e.g. a saved table prepared before whole-line guessed proxies were zeroed on mode-1
        // rows) must never pass that guessed freight onto untagged neighbours in the same run.
        if traffic_modes[median] == 1 && GUESSED_TRAIN_SOURCES.contains(&median_trains.source[1]) {
            clear_guessed_freight(&mut median_trains);
        }
        // A freight-eligible row joined without a switch to a longer high-speed piece whose
        // guessed freight was zeroed by speed (not `traffic_mode == 1`) takes its freight from
        // the freight-eligible rows of the run; untagged pieces inside a `traffic_mode == 1` run
        // still inherit zero.
        let eligible_freight_fallback = if !takes_freight[median]
            && traffic_modes[median] != 1
            && GUESSED_TRAIN_SOURCES.contains(&median_trains.source[1])
        {
            // A row's own share (a station pair's, a section's division) is no donor: given to the
            // run's other rows it spread a share the partition had placed (Sol 5 of the review of
            // 2026-12-05).
            let mut eligible: Vec<usize> = members
                .iter()
                .copied()
                .filter(|&index| takes_freight[index] && !shared_freight[index])
                .collect();
            (!eligible.is_empty()).then(|| {
                let freight_median = length_weighted_median(
                    &mut eligible,
                    |index| rows[index].length_m,
                    |index| trains[index].freight.iter().sum::<f64>(),
                );
                trains[freight_median]
            })
        } else {
            None
        };
        for index in members {
            // The run's trains, but a passenger route of the map runs on the row's own line or not.
            let mut row_trains = Trains {
                on_passenger_route: trains[index].on_passenger_route,
                ..median_trains
            };
            // Passengers the corridor partition shared among a line's tracks stay each row's own,
            // nor does a row take them from the run's median: the median put a half back over a
            // run that a third track beside its end divided into halves and thirds, and a
            // passenger train onto a freight-only continuation (review of 2026-12-04).
            if shared_passengers[index] || shared_passengers[median] || traffic_modes[index] == 2 {
                let own = trains[index];
                row_trains.passenger = own.passenger;
                row_trains.missing_calendar_estimate[0] = own.missing_calendar_estimate[0];
                row_trains.status[0] = own.status[0];
                row_trains.source[0] = own.source[0];
            }
            // Freight the partition shared (a station pair's) or a section divided stays each row's
            // own in the same way, nor does a freight-eligible row of the run replace it: the
            // fallback beside a high-speed median overwrote a station pair's share it kept (review
            // of 2026-12-05).
            let own_freight = shared_freight[index] || shared_freight[median];
            if own_freight {
                let own = trains[index];
                row_trains.freight = own.freight;
                row_trains.missing_calendar_estimate[1] = own.missing_calendar_estimate[1];
                row_trains.status[1] = own.status[1];
                row_trains.source[1] = own.source[1];
            }
            if !takes_freight[index] && GUESSED_TRAIN_SOURCES.contains(&row_trains.source[1]) {
                clear_guessed_freight(&mut row_trains);
            } else if takes_freight[index]
                && !own_freight
                && let Some(fallback) = eligible_freight_fallback
            {
                row_trains.freight = fallback.freight;
                row_trains.missing_calendar_estimate[1] = fallback.missing_calendar_estimate[1];
                row_trains.status[1] = fallback.status[1];
                row_trains.source[1] = fallback.source[1];
            }
            resolved[index] = row_trains;
        }
    }
    Ok(resolved)
}

fn read_missing_calendar_estimate(
    batch: &RecordBatch,
    row: usize,
) -> Result<[[f64; PERIODS]; 2], String> {
    let mut result = [[0.0; PERIODS]; 2];
    let mut present = 0;
    for (category, label) in ["passenger", "freight"].iter().enumerate() {
        for (period, name) in ["day", "evening", "night"].iter().enumerate() {
            if let Some(array) =
                batch.column_by_name(&format!("{label}_missing_calendar_estimate_{name}"))
            {
                let value = array.as_primitive::<Float64Type>().value(row);
                let total = column(batch, &format!("trains_{label}_{name}"))?
                    .as_primitive::<Float64Type>()
                    .value(row);
                if !value.is_finite() || value < 0.0 || value > total {
                    return Err(
                        "railways.arrow: invalid missing-calendar estimate component".into(),
                    );
                }
                result[category][period] = value;
                present += 1;
            }
        }
    }
    if present != 0 && present != 6 {
        return Err("railways.arrow: incomplete missing-calendar estimate components".into());
    }
    Ok(result)
}

impl Trains {
    pub fn scaled(
        self,
        tables: &SourceTables,
        kind: RailType,
        iso: [u8; 2],
        tier: Tier,
        region: FreightRegion,
    ) -> ([f64; PERIODS], [f64; PERIODS], [f64; 2]) {
        let [freight, passenger] = train_scales(
            tables.train_scales.get(iso),
            kind,
            [self.source[1], self.source[0]],
            tier,
            self.on_passenger_route,
        );
        let mut result = [self.passenger, self.freight];
        let mut estimated_shares = [0.0; 2];
        for (category, scale) in [passenger, freight].into_iter().enumerate() {
            let total: f64 = result[category].iter().sum();
            if total > 0.0 {
                estimated_shares[category] =
                    self.missing_calendar_estimate[category].iter().sum::<f64>() / total;
            }
            result[category] = result[category].map(|value| value * scale);
            if category == 1
                && region == FreightRegion::Europe
                && GUESSED_TRAIN_SOURCES.contains(&self.source[category])
            {
                let scaled_total: f64 = result[category].iter().sum();
                result[category] = tables
                    .freight_period_shares
                    .map(|share| share * scaled_total);
            }
        }
        (result[0], result[1], estimated_shares)
    }
}

#[cfg(test)]
#[path = "rail_traffic_tests.rs"]
mod tests;
