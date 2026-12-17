//! Operating intervals distinguish observed state from unknown historical operation.

use anyhow::{Result, ensure};
use chrono::NaiveDate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Unknown,
    Operating,
    Inactive,
}

pub fn date(value: &str) -> Result<NaiveDate> {
    Ok(NaiveDate::parse_from_str(value, "%Y-%m-%d")?)
}

fn dated_bounds(value: &str) -> Result<(NaiveDate, NaiveDate)> {
    if value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit()) {
        let year = value.parse()?;
        return Ok((
            NaiveDate::from_ymd_opt(year, 1, 1)
                .ok_or_else(|| anyhow::anyhow!("invalid opening year"))?,
            NaiveDate::from_ymd_opt(year, 12, 31)
                .ok_or_else(|| anyhow::anyhow!("invalid closing year"))?,
        ));
    }
    let day = date(value)?;
    Ok((day, day))
}

pub fn opens_after(start: Option<&str>, cutoff: &str) -> Result<bool> {
    let cutoff = date(cutoff)?;
    let start = start.map(dated_bounds).transpose()?;
    Ok(start.is_some_and(|d| d.0 >= cutoff))
}

pub fn operation_at(
    start: Option<&str>,
    end: Option<&str>,
    observed: &str,
    state: u8,
    cutoff: &str,
) -> Result<Operation> {
    let cutoff = date(cutoff)?;
    let observed = date(observed)?;
    let start = start.map(dated_bounds).transpose()?;
    let end = end.map(dated_bounds).transpose()?;
    ensure!(state <= 2, "invalid facility operating state");
    ensure!(
        start.zip(end).is_none_or(|(a, b)| a.0 <= b.1),
        "reversed facility interval"
    );
    if start.is_some_and(|d| d.0 >= cutoff) || end.is_some_and(|d| d.1 < cutoff) {
        return Ok(Operation::Inactive);
    }
    // A year-only date cannot establish which side of a day inside that year the event falls on.
    if start.is_some_and(|d| d.0 < cutoff && d.1 >= cutoff)
        || end.is_some_and(|d| d.0 < cutoff && d.1 >= cutoff)
    {
        return Ok(Operation::Unknown);
    }
    if (start.is_some_and(|d| d.1 < cutoff) && (end.is_some_and(|d| d.0 >= cutoff) || state == 1))
        || (start.is_none() && end.is_some_and(|d| d.0 >= cutoff))
    {
        return Ok(Operation::Operating);
    }
    if observed >= cutoff {
        return Ok(Operation::Unknown);
    }
    Ok(match state {
        1 => Operation::Operating,
        2 => Operation::Inactive,
        _ => Operation::Unknown,
    })
}

#[derive(Clone, Copy)]
pub struct OperatingEvidence<'a> {
    facility: &'a super::records::Facility,
    evidence_operation: Operation,
    pub operation: Operation,
    states: u8,
    same_snapshot: bool,
}

impl<'a> OperatingEvidence<'a> {
    pub fn new(facility: &'a super::records::Facility, cutoff: &str) -> Result<Self> {
        let operation = operation_at(
            facility.operating_from.as_deref(),
            facility.operating_until.as_deref(),
            &facility.observed_on,
            facility.operating_state,
            cutoff,
        )?;
        Ok(Self {
            facility,
            evidence_operation: operation,
            operation,
            states: match operation {
                Operation::Unknown => 1,
                Operation::Operating => 2,
                Operation::Inactive => 4,
            },
            same_snapshot: true,
        })
    }
    pub fn merge(&mut self, other: Self) {
        self.same_snapshot &= self.facility.observed_on == other.facility.observed_on;
        self.states |= other.states;
        // Different registers can describe different tenants. Their dates cannot order a site's
        // closure; a working unit in one common snapshot does keep that site operating.
        self.operation = match self.states {
            2 | 3 => Operation::Operating,
            4 => Operation::Inactive,
            6 | 7 if self.same_snapshot => Operation::Operating,
            _ => Operation::Unknown,
        };
        // The selected observation must support the aggregate state, including its interval bounds.
        let current_supports_state = self.evidence_operation == self.operation;
        let other_supports_state = other.evidence_operation == self.operation;
        if other_supports_state && !current_supports_state
            || other_supports_state == current_supports_state
                && (
                    &other.facility.observed_on,
                    &other.facility.evidence_identity,
                ) > (&self.facility.observed_on, &self.facility.evidence_identity)
        {
            self.facility = other.facility;
            self.evidence_operation = other.evidence_operation;
        }
    }
    pub fn stamp_operation(&self, site: &mut super::records::Facility) {
        site.operation_identity = self.facility.evidence_identity.clone();
        site.operating_from = (self.operation != Operation::Unknown)
            .then(|| self.facility.operating_from.clone())
            .flatten();
        site.operating_until = (self.operation != Operation::Unknown)
            .then(|| self.facility.operating_until.clone())
            .flatten();
        site.observed_on = self.facility.observed_on.clone();
        site.operating_state = match self.operation {
            Operation::Unknown => 0,
            Operation::Operating => 1,
            Operation::Inactive => 2,
        };
    }
}

#[cfg(test)]
#[path = "temporal_tests.rs"]
mod tests;
