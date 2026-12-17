//! Keep the exact dates for which a timetable defines service or a known zero.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub window_days: u16,
    pub covered: [u64; 6],
}

impl Coverage {
    pub fn from_days(days: &[bool]) -> Result<Self, String> {
        if days.is_empty() || days.len() > 366 {
            return Err("rail flow window must contain between one and 366 days".into());
        }
        let mut result = Self {
            window_days: days.len() as u16,
            covered: [0; 6],
        };
        for (index, covered) in days.iter().enumerate() {
            if *covered {
                result.covered[index / 64] |= 1 << (index % 64);
            }
        }
        Ok(result)
    }

    pub fn validate(self) -> Result<(), String> {
        if self.window_days > 366
            || (usize::from(self.window_days)..384)
                .any(|index| self.covered[index / 64] & (1 << (index % 64)) != 0)
        {
            return Err("rail coverage contains a day outside its flow window".into());
        }
        Ok(())
    }

    pub fn covered_days(self) -> u32 {
        self.covered.iter().map(|bits| bits.count_ones()).sum()
    }

    pub fn contains(self, index: usize) -> bool {
        index < usize::from(self.window_days) && self.covered[index / 64] & (1 << (index % 64)) != 0
    }

    pub fn missing_fraction(self) -> f64 {
        if self.window_days == 0 {
            return 0.0;
        }
        let covered = self.covered_days();
        f64::from(u32::from(self.window_days) - covered) / f64::from(self.window_days)
    }
}

#[cfg(test)]
#[path = "coverage_tests.rs"]
mod tests;
