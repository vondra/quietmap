//! Progressive ring-update emission, finalisation, parallel line/track/surroundings attachment
//! and `Update` construction for `place::run::PlaceRun`.

use crate::place::reduce::{finalize_place, partial_place};
use crate::place::rows::{attach_row_lines, evaluate_opened_source};
use crate::place::run::PlaceRun;
use crate::place::setup::compute_surroundings;
use crate::update::{Statistics, Update};
use std::time::Instant;

impl<'a> PlaceRun<'a> {
    pub(crate) fn emit_update(
        &mut self,
        ring: u32,
        emit: &mut dyn FnMut(&Update) -> Result<(), String>,
    ) -> Result<(), String> {
        let last_ring = ring == self.total_rings;
        let eval_receivers = last_ring
            .then(|| Self::build_eval_receivers(&self.place, &self.ground, &self.obstacles));
        let (pieces, arrival) = if last_ring && !self.options.source.is_empty() {
            evaluate_opened_source(
                &mut self.layers,
                &self.place,
                eval_receivers.as_deref().expect("last ring eval receivers"),
                &self.kept_source_candidates,
                &self.options.source,
                self.options.piece,
                &self.attributes,
            )?
        } else {
            (Vec::new(), None)
        };

        let mut listed_flights = self.aircraft.flights.loudest();
        let (mut out, surroundings_out) = if !last_ring {
            (partial_place(&self.layers, &self.place), None)
        } else {
            let mut fin = finalize_place(
                &mut self.layers,
                &self.place,
                eval_receivers.as_deref().expect("last ring eval receivers"),
                &listed_flights,
                &self.aircraft.energy,
                &self.aircraft.passes,
                &self.aircraft.kinds,
                &self.attributes,
                &self.cache,
                self.options.exact,
                self.place.ring_seed(self.lat, self.lon, ring),
            )?;
            let run_surroundings = || {
                compute_surroundings(
                    &self.place.frame,
                    &self.obstacles,
                    self.place.building.as_ref().map(|b| &b.footprint),
                    self.options.surroundings.as_ref(),
                )
            };
            let surroundings = if self.options.source.is_empty() {
                let track_started = Instant::now();
                let ((lines_res, tracks_res), surroundings) = rayon::join(
                    || {
                        rayon::join(
                            || {
                                attach_row_lines(
                                    &mut fin.rows,
                                    &self.cache,
                                    &self.place,
                                    &self.obstacles,
                                )
                            },
                            || {
                                crate::aircraft::tracks::attach(
                                    &self.release.year_root,
                                    &mut listed_flights,
                                    [self.place.anchor_lat, self.place.anchor_lon],
                                )
                            },
                        )
                    },
                    run_surroundings,
                );
                lines_res?;
                let (track_files, track_bytes) = tracks_res?;
                self.stats.reads += track_files;
                self.stats.bytes += track_bytes;
                self.stats.read_seconds += track_started.elapsed().as_secs_f64();
                surroundings
            } else {
                run_surroundings()
            };
            (fin, surroundings)
        };

        let display_record = |display, layer| self.cache.record(display, layer);
        let (fine_tiles, fine_bytes) = self.ground.fine_read();
        let update = Update {
            partial: !last_ring,
            percentiles: out.percentiles,
            loudness: out.loudness,
            rest_share: out.rest_share,
            aircraft_kinds: out.aircraft_kinds,
            aircraft_events: Some(self.aircraft_events),
            lat: self.lat,
            lon: self.lon,
            frame: self.place.frame,
            receiver_altitude_m: self.anchor_altitude_m,
            reflection_db: if self.place.is_outdoor() {
                self.place.receivers[0].reflection_db
            } else {
                0.0
            },
            weather: last_ring.then_some(self.place.weather),
            building: self.place.building.as_ref().map(|b| b.click),
            facade_exposure: out.facade_exposure,
            surroundings: surroundings_out,
            layers: std::mem::take(&mut out.layers),
            rows: std::mem::take(&mut out.rows),
            flights: listed_flights,
            unmodelled: &self.place.unmodelled,
            pieces,
            arrival,
            statistics: Statistics {
                rings_read: ring,
                reads: self.stats.reads + fine_tiles as usize,
                bytes: self.stats.bytes + fine_bytes,
                read_seconds: self.stats.read_seconds,
                candidate_seconds: self.stats.candidate_seconds,
                evaluate_seconds: self.stats.evaluate_seconds,
                elapsed_seconds: self.stats.started.elapsed().as_secs_f64(),
            },
            display_record: &display_record,
        };
        emit(&update)
    }
}
