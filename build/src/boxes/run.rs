//! Builds many squares at once in one process: the largest first, so that the longest start first
//! and the small ones fill the threads to the end; as many at a time as a memory budget admits,
//! a smaller square taking what a larger one waiting for memory leaves (a square needing more
//! than the whole budget runs once the others are done). Each square runs on a driver thread of
//! its own, outside the thread pool, and gives the pool only its parallel work inside: a pool
//! thread waiting for part of one square then takes part of another, never a whole square, which
//! would hold the first square (and its memory) until the second is done (on 2026-10-16 squares
//! spawned onto the pool itself nested 390 deep and left most of its threads asleep).

use crate::dev4::Square;
use std::any::Any;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, PoisonError};

/// A square to build: the work its size stands for (any unit, compared between squares) and the
/// memory it may take at most (bytes).
pub struct Job {
    pub square: Square,
    pub work: u64,
    pub memory: u64,
}

/// The squares not yet started, the memory left, and the first failure.
struct Queue {
    jobs: Vec<Job>,
    memory: u64,
    failure: Option<String>,
}

/// One square's reserved memory: returns the reservation, records any failure and wakes waiting
/// drivers under one lock on every exit (normal return, error or unwind).
struct Reservation<'a> {
    queue: &'a Mutex<Queue>,
    changed: &'a Condvar,
    memory: u64,
    failure: Option<String>,
}

impl Reservation<'_> {
    fn fail(mut self, error: String) {
        self.failure = Some(error);
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(error) = self.failure.take() {
            queue.failure.get_or_insert(error);
        }
        queue.memory += self.memory;
        self.changed.notify_all();
    }
}

fn format_panic_message(square: Square, payload: &(dyn Any + Send)) -> String {
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic");
    format!("square {}/{}: panicked: {message}", square.x, square.y)
}

/// Drops a caught panic's payload; one whose destructor panics again is forgotten, so neither can
/// unwind the driver past the square's error (the caveat in `std::panic::catch_unwind`'s documentation).
fn drop_payload(payload: Box<dyn Any + Send>) {
    if let Err(again) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
        std::mem::forget(again);
    }
}

fn run_log(
    square: Square,
    log: &(impl Fn(&str) -> Result<(), String> + Sync),
    line: &str,
) -> Result<(), String> {
    match catch_unwind(AssertUnwindSafe(|| log(line))) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(format!(
            "square {}/{}: log write failed: {error}",
            square.x, square.y
        )),
        Err(payload) => {
            let message = format_panic_message(square, &*payload);
            drop_payload(payload);
            Err(message)
        }
    }
}

/// Builds every job's square with `build`, which returns the line to log; stops starting squares
/// after the first error or panic and returns it once the running ones are done.
pub fn build_squares(
    jobs: Vec<Job>,
    budget: u64,
    build: impl Fn(Square) -> Result<String, String> + Sync,
) -> Result<(), String> {
    build_squares_with_log(jobs, budget, build, |line| {
        writeln!(std::io::stderr(), "{line}").map_err(|error| error.to_string())
    })
}

fn build_squares_with_log(
    mut jobs: Vec<Job>,
    budget: u64,
    build: impl Fn(Square) -> Result<String, String> + Sync,
    log: impl Fn(&str) -> Result<(), String> + Sync,
) -> Result<(), String> {
    for job in &mut jobs {
        job.memory = job.memory.min(budget);
    }
    jobs.sort_by(|a, b| b.work.cmp(&a.work).then(a.square.cmp(&b.square)));
    let queue = Mutex::new(Queue {
        jobs,
        memory: budget,
        failure: None,
    });
    let changed = Condvar::new();
    // Twice the pool's threads: a small square's serial part (reading, the day loop) runs on its
    // driver while the others keep the pool busy.
    let drivers = 2 * rayon::current_num_threads();
    let next_job = || -> Option<(Square, Reservation<'_>)> {
        let mut queue_guard = queue.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if queue_guard.jobs.is_empty() || queue_guard.failure.is_some() {
                return None;
            }
            let left = queue_guard.memory;
            if let Some(index) = queue_guard.jobs.iter().position(|job| job.memory <= left) {
                let job = queue_guard.jobs.remove(index);
                queue_guard.memory -= job.memory;
                return Some((
                    job.square,
                    Reservation {
                        queue: &queue,
                        changed: &changed,
                        memory: job.memory,
                        failure: None,
                    },
                ));
            }
            queue_guard = changed
                .wait(queue_guard)
                .unwrap_or_else(PoisonError::into_inner);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..drivers {
            scope.spawn(|| {
                while let Some((square, reservation)) = next_job() {
                    match catch_unwind(AssertUnwindSafe(|| build(square))) {
                        Ok(Ok(line)) => {
                            // Return the reservation and wake waiters before logging so a failed
                            // or slow log write cannot strand another square behind this budget.
                            drop(reservation);
                            if let Err(error) = run_log(square, &log, &line) {
                                let mut queue =
                                    queue.lock().unwrap_or_else(PoisonError::into_inner);
                                queue.failure.get_or_insert(error);
                                changed.notify_all();
                            }
                        }
                        Ok(Err(error)) => reservation.fail(error),
                        Err(payload) => {
                            // Extract the message and release the reservation before dropping the
                            // payload: a panicking payload destructor cannot strand the queue.
                            let message = format_panic_message(square, &*payload);
                            reservation.fail(message);
                            drop_payload(payload);
                        }
                    }
                }
            });
        }
    });
    let queue = queue.into_inner().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(queue.memory, budget);
    match queue.failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
