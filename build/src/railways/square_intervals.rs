//! Source-way intervals grouped in a deterministic summation order for finalization.
use super::types::RowTraffic;
use std::collections::HashMap;
#[derive(Clone, Debug)]
pub struct Interval {
    pub missing_calendar_estimate: [f64; 2],
    pub osm_id: i64,
    pub segment_idx: i16,
    pub from_m: f64,
    pub to_m: f64,
    pub country: [u8; 2],
    pub source_id: u16,
    pub passenger: f64,
    pub freight: f64,
    pub passenger_status: u8,
    pub freight_status: u8,
    pub matching: u8,
    /// The stop observation that stamps this interval (`local_match`), 0 for any other claim.
    pub stop: u32,
    /// Pre-allocated per-track traffic for crossing-backed cross-sections (`None` otherwise),
    /// boxed: few claims carry one, and a claim is held for every train of every pattern on
    /// every track its line runs on (the twin tracks' claims doubled them on double lines).
    pub resolved_section: Option<Box<RowTraffic>>,
}
impl Interval {
    /// The claim of one track carrying `share` of its observation's passenger trains by the
    /// passenger trains' corridor partition (`twin_tracks`), marked as the track's own count; it
    /// is no evidence of freight, which the freight trains' partition shares (`shared_freight`).
    pub fn shared_passengers(mut self, share: f64) -> Self {
        self.matching |= super::encode::MATCHING_SHARED_BY_TRACKS;
        self.passenger *= share;
        self.missing_calendar_estimate[0] *= share;
        self.freight = 0.0;
        self.missing_calendar_estimate[1] = 0.0;
        self.freight_status = super::merge::STATUS_UNKNOWN;
        self
    }

    /// The claim of one track carrying `share` of its observation's freight trains by the freight
    /// trains' corridor partition, marked as the track's own count, and no evidence of passengers.
    pub fn shared_freight(mut self, share: f64) -> Self {
        self.matching |= super::encode::MATCHING_SHARED_BY_TRACKS;
        self.freight *= share;
        self.missing_calendar_estimate[1] *= share;
        self.passenger = 0.0;
        self.missing_calendar_estimate[0] = 0.0;
        self.passenger_status = super::merge::STATUS_UNKNOWN;
        self
    }
}

pub type Intervals = HashMap<(i64, i16), Vec<Interval>>;
pub fn grouped(mut rows: Vec<(Interval, i64)>) -> Intervals {
    rows.sort_by(|(a, ao), (b, bo)| {
        (a.osm_id, a.segment_idx, a.source_id, a.country)
            .cmp(&(b.osm_id, b.segment_idx, b.source_id, b.country))
            .then_with(|| a.from_m.total_cmp(&b.from_m))
            .then_with(|| a.to_m.total_cmp(&b.to_m))
            .then_with(|| ao.cmp(bo))
    });
    let mut groups = HashMap::<_, Vec<Interval>>::new();
    for (row, _) in rows {
        groups
            .entry((row.osm_id, row.segment_idx))
            .or_default()
            .push(row);
    }
    groups
}
