//! Tests for `run`.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Barrier, mpsc};
use std::time::Duration;

fn job(x: u32, work: u64, memory: u64) -> Job {
    Job {
        square: Square { x, y: 0 },
        work,
        memory,
    }
}

fn run_within<T: Send + 'static>(
    deadline: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(deadline)
        .expect("build_squares did not finish before the deadline")
}

/// A driver that panics returns its memory, wakes waiting drivers and fails the step with the
/// panic's message instead of leaving the remaining drivers waiting forever.
#[test]
fn a_panicking_square_fails_the_step_and_returns_its_memory() {
    let (error, ran) = run_within(Duration::from_secs(5), || {
        let both_running = Barrier::new(2);
        let ran = AtomicUsize::new(0);
        let jobs = vec![job(1, 30, 60), job(2, 20, 40), job(3, 10, 60)];
        let error = build_squares(jobs, 100, |square| {
            ran.fetch_add(1, Ordering::Relaxed);
            match square.x {
                1 => {
                    both_running.wait();
                    panic!("installation mixes of a tile");
                }
                2 => {
                    both_running.wait();
                    Ok("square 2/0: ok".into())
                }
                other => Ok(format!("square {other}/0: ok")),
            }
        })
        .unwrap_err();
        (error, ran.load(Ordering::Relaxed))
    });
    assert!(error.contains("1/0"), "{error}");
    assert!(error.contains("installation mixes of a tile"), "{error}");
    assert_eq!(ran, 2);
}

/// A failing log write after a finished square returns an ordinary error and releases the
/// square's memory first, so a waiting square is never stranded behind it.
#[test]
fn a_failing_log_line_returns_an_error_without_stranding_waiting_squares() {
    let (error, ran) = run_within(Duration::from_secs(5), || {
        let ran = AtomicUsize::new(0);
        let job2_started = Barrier::new(2);
        let jobs = vec![job(1, 20, 100), job(2, 10, 1)];
        let error = build_squares_with_log(
            jobs,
            100,
            |square| {
                ran.fetch_add(1, Ordering::Relaxed);
                if square.x == 2 {
                    job2_started.wait();
                }
                Ok(format!("square {}/0: ok", square.x))
            },
            |line| {
                if line.contains("1/0") {
                    // Must run after square 1 returned its full-budget reservation, otherwise
                    // square 2 can never start and this blocks until the deadline.
                    job2_started.wait();
                    Err("no space left on device".into())
                } else {
                    Ok(())
                }
            },
        )
        .unwrap_err();
        (error, ran.load(Ordering::Relaxed))
    });
    assert!(error.contains("1/0"), "{error}");
    assert!(error.contains("no space left on device"), "{error}");
    assert_eq!(ran, 2);
}

/// A failing log line (even a panicking logger) beside an already recorded build error never
/// unwinds out of `build_squares` and preserves the build's own diagnostic.
#[test]
fn a_failing_build_keeps_its_error_beside_a_failing_log() {
    let error = run_within(Duration::from_secs(5), || {
        let both_started = Barrier::new(2);
        let err_about_to_return = Barrier::new(2);
        let jobs = vec![job(1, 30, 50), job(2, 20, 50), job(3, 10, 50)];
        build_squares_with_log(
            jobs,
            100,
            |square| match square.x {
                1 => {
                    both_started.wait();
                    Ok("square 1/0: ok".into())
                }
                2 => {
                    both_started.wait();
                    err_about_to_return.wait();
                    Err("square 2/0: corrupt input".into())
                }
                other => Ok(format!("square {other}/0: ok")),
            },
            |line| {
                if line.contains("1/0") {
                    err_about_to_return.wait();
                    // Square 2's driver records its error right after the barrier; nothing in the
                    // queue is observable from here, so give it ample time on a loaded machine.
                    std::thread::sleep(Duration::from_millis(500));
                    panic!("stderr write panicked");
                }
                Ok(())
            },
        )
        .unwrap_err()
    });
    assert!(error.contains("square 2/0: corrupt input"), "{error}");
}

/// A build that unwinds with a `panic_any` payload whose own destructor panics still returns
/// its full-budget reservation, wakes waiting drivers and fails with the square's error.
#[test]
fn a_panicking_payload_destructor_still_returns_its_memory() {
    struct DropPanics;
    impl Drop for DropPanics {
        fn drop(&mut self) {
            panic!("payload drop panicked");
        }
    }

    let (error, ran) = run_within(Duration::from_secs(5), || {
        let ran = AtomicUsize::new(0);
        let jobs = vec![job(1, 20, 100), job(2, 10, 1)];
        let error = build_squares(jobs, 100, |square| {
            ran.fetch_add(1, Ordering::Relaxed);
            match square.x {
                1 => std::panic::panic_any(DropPanics),
                other => Ok(format!("square {other}/0: ok")),
            }
        })
        .unwrap_err();
        (error, ran.load(Ordering::Relaxed))
    });
    assert!(error.contains("1/0"), "{error}");
    assert_eq!(ran, 1);
}
