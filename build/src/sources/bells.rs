//! Church bells as events (research 2026-10-02, building-plant, and 2026-10-04, calls-to-prayer):
//! the Christian places of worship and bell towers of OpenStreetMap in Europe, where the research
//! found what they ring. dev4 gave every place of worship of the world a steady 72 dB(A) "bells,
//! fleet average": a steady source where bells ring minutes a day, and far under their energy.
//!
//! What rings: the prayer ringing three times a day (the Angelus at 06-07, 12 and 18-19 h,
//! Württemberg's Gebetläuten three or four times, 1-5 minutes: three minutes taken, the morning one
//! before 07 h in the night period), the Sunday service's peal (7-8 minutes, once a week), and the
//! clock events of the admitted national-practice table. Orthodox churches ring no Angelus:
//! they ring before their services, Saturday's vespers
//! and Sunday's liturgy (five minutes each, a judgment: the Russian call to service lasts a psalm's
//! reading, no count or level was found); a church without a mapped denomination takes its
//! country's. Sound power while ringing: a parish church's peal 114 dB(A) (110-118), a cathedral's
//! 122 (120-125), a clock's strike 110 (LUBW: LAFmax 71 dB at about 30 m), a lone bell tower's
//! single bell 109 (a parish peal's three or four bells, one of them). The bells hang in the tower:
//! three quarters of the church's height, at least 15 m (a cathedral 30, a bell tower 6). Their
//! partials lie between 250 Hz and 2 kHz. Places of worship of other religions or none mapped keep
//! their building's plant.

use super::Converted;
use super::events::{DAY, EVENING, EventSchedule, NIGHT, push_event_source};
use super::worship::{
    Denomination, Host, Religion, SiteKind, WorshipSite, first, groups, nearest_host,
};
use crate::dev4::Square;
use crate::source_tables::SourceTables;
use physics::bands::BANDS;

const PRAYER_RINGING_S: f64 = 180.0;
const SUNDAY_PEAL_S: f64 = 450.0;
const ORTHODOX_RINGING_S: f64 = 300.0;
const PEAL_LW_DBA: f64 = 114.0;
const CATHEDRAL_PEAL_LW_DBA: f64 = 122.0;
const LONE_BELL_LW_DBA: f64 = 109.0;
const STRIKE_LW_DBA: f64 = 110.0;
/// Partials between 250 Hz and 2 kHz (63 Hz to 8 kHz octaves).
const BELL_SPECTRUM: [f64; BANDS] = [-25.0, -15.0, -6.0, -1.0, 0.0, -3.0, -9.0, -16.0];

impl WorshipSite {
    /// Whether it rings: a church, cathedral or bell tower of no other religion (a church building
    /// names its religion), a Christian place of worship; chapels never (the research has nothing
    /// on their bells).
    pub fn rings(&self) -> bool {
        match self.kind {
            SiteKind::BellTower | SiteKind::Church | SiteKind::Cathedral => {
                matches!(self.religion, Religion::Christian | Religion::Unknown)
            }
            SiteKind::Chapel | SiteKind::Minaret => false,
            SiteKind::Other => self.religion == Religion::Christian,
        }
    }
}

/// What a church's bells ring in a country at `peal_lw_dba`, the Orthodox ones before their
/// services and the others the Angelus, the Sunday peal and the clock where the country's strike;
/// `None` without an admitted country practice.
pub fn schedule(
    tables: &SourceTables,
    country_iso: u16,
    peal_lw_dba: f64,
    orthodox: bool,
) -> Option<EventSchedule> {
    let practice = tables.church_bells.get(country_iso.to_le_bytes())?;
    let mut plan = EventSchedule::default();
    if orthodox {
        plan.add(DAY, 2.0 / 7.0, ORTHODOX_RINGING_S, peal_lw_dba);
        return Some(plan);
    }
    // Prayer ringing at noon and in the evening by day, in the morning before 07 h by night; the
    // Sunday peal by day, a seventh of the days.
    plan.add(DAY, 2.0, PRAYER_RINGING_S, peal_lw_dba);
    plan.add(DAY, 1.0 / 7.0, SUNDAY_PEAL_S, peal_lw_dba);
    plan.add(NIGHT, 1.0, PRAYER_RINGING_S, peal_lw_dba);
    if practice.strikes_per_hour > 0.0 {
        plan.add(
            DAY,
            12.0 * practice.strikes_per_hour,
            practice.strike_seconds,
            STRIKE_LW_DBA,
        );
        plan.add(
            EVENING,
            4.0 * practice.strikes_per_hour,
            practice.strike_seconds,
            STRIKE_LW_DBA,
        );
        plan.add(
            NIGHT,
            practice.night_strikes,
            practice.strike_seconds,
            STRIKE_LW_DBA,
        );
    }
    Some(plan)
}

/// The bells' height: three quarters of the church's, at least 15 m (a cathedral 30, a bell tower
/// three quarters of its mapped height, else 6 m).
pub fn bell_height_m(kind: SiteKind, building_height_m: f64) -> f64 {
    match kind {
        SiteKind::Cathedral => (0.75 * building_height_m).max(30.0),
        SiteKind::BellTower if building_height_m > 0.0 => 0.75 * building_height_m,
        SiteKind::BellTower => 6.0,
        _ => (0.75 * building_height_m).max(15.0),
    }
}

/// The bells of the square's Christian churches, cathedrals and bell towers: the sites within
/// reach of each other ring as one (from the bell tower where one is mapped), from the building
/// nearest them (a place of worship first), screened by everything but that building. Returns how
/// many ring.
pub fn convert_bells(
    tables: &SourceTables,
    (sites, square): (&[&WorshipSite], Square),
    hosts: &[Host],
    country_iso: u16,
    out: &mut Vec<Converted>,
) -> usize {
    let ringing: Vec<&WorshipSite> = sites.iter().copied().filter(|site| site.rings()).collect();
    let mut rung = 0;
    for group in groups(&ringing) {
        let members = || group.iter().map(|&m| ringing[m]);
        let kind = if members().any(|site| site.kind == SiteKind::Cathedral) {
            SiteKind::Cathedral
        } else if members().all(|site| site.kind == SiteKind::BellTower) {
            SiteKind::BellTower
        } else {
            SiteKind::Church
        };
        let orthodox = members().any(|site| site.denomination == Denomination::Orthodox)
            || (members().all(|site| site.denomination == Denomination::Untagged)
                && tables
                    .church_bells
                    .get(country_iso.to_le_bytes())
                    .is_some_and(|practice| practice.orthodox));
        let peal = match kind {
            SiteKind::Cathedral => CATHEDRAL_PEAL_LW_DBA,
            SiteKind::BellTower => LONE_BELL_LW_DBA,
            _ => PEAL_LW_DBA,
        };
        let Some(plan) = schedule(tables, country_iso, peal, orthodox) else {
            continue;
        };
        // The bells hang in a mapped tower where there is one, else in the church; the square of
        // that site rings them (a group across a square's edge rings once).
        let tower = first(members().filter(|site| site.kind == SiteKind::BellTower));
        let Some(at) = tower.or_else(|| first(members())) else {
            continue;
        };
        if at.square() != square {
            continue;
        }
        let point = (at.lat, at.lon);
        let host = nearest_host(point, hosts);
        let (centre, height_m) = match (tower, host) {
            (Some(tower), _) if tower.height_m > 0.0 => (point, 0.75 * tower.height_m),
            (Some(_), host) => (point, bell_height_m(kind, host.map_or(0.0, |h| h.height_m))),
            (None, Some(host)) => (host.centre, bell_height_m(kind, host.height_m)),
            (None, None) => (point, bell_height_m(kind, at.height_m)),
        };
        let (footprint_id, name) = host.map_or((0, ""), |h| (h.footprint_id, h.worship_name()));
        let key = format!("{:.6},{:.6}", point.0, point.1);
        push_event_source(
            (centre, height_m, footprint_id),
            ("church_bells", name),
            (&plan, BELL_SPECTRUM),
            (&key, host.and_then(Host::object)),
            out,
        );
        rung += 1;
    }
    rung
}

#[cfg(test)]
#[path = "bells_tests.rs"]
mod tests;
