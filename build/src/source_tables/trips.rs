//! Building trip observations used before the road traffic models can be fitted.
use super::{CountryTable, table};
use crate::year::{Kind, YearInputs};

pub struct TripRates {
    pub dwelling_trips: CountryTable<f64>,
    pub hotel_trip_rate: f64,
}

impl TripRates {
    pub fn read(inputs: &YearInputs) -> Result<Self, String> {
        Ok(Self {
            dwelling_trips: CountryTable::read(inputs, Kind::DwellingTrips)?,
            hotel_trip_rate: table::single_row(inputs, Kind::HotelTripRate)?,
        })
    }
}

#[cfg(test)]
#[path = "trips_tests.rs"]
mod tests;
