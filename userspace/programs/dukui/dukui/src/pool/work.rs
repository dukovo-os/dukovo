// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A loop's pieces shared out on the CPU pool: what `dukui::par` and a
//! frame's pieces run on (section 38.2).
//!
//! The pieces sit behind one shared counter. The thread that runs the loop
//! claims pieces too, and the pool's helpers claim the rest; once the
//! counter has passed the last piece, the loop's thread waits only for the
//! pieces helpers are running, and helpers still queued are taken back
//! unrun. So a waiting loop helps only itself and never waits on a queue.
//! Results land in piece order, so they are the same bits however many
//! threads took part. A loop on a blocking thread claims nothing: its
//! pieces run on the CPU pool while it waits (section 38.3).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::Role;
use crate::{Priority, context, log};

/// A loop on the UI thread longer than this holds up the frame.
const LONG_ON_THE_UI_THREAD: Duration = Duration::from_millis(2);

struct Shared<'a, T> {
    piece: &'a (dyn Fn(usize) -> T + Sync),
    next: AtomicUsize,
    results: Vec<Mutex<Option<T>>>,
    done: Mutex<usize>,
    finished: Condvar,
    /// A piece panicked: a thread waiting for every piece stops waiting.
    panicked: AtomicBool,
}

impl<T> Shared<'_, T> {
    /// Claims and runs pieces until the counter passes the last.
    fn claim(&self) {
        struct OnPanic<'s>(&'s AtomicBool, &'s Condvar);
        impl Drop for OnPanic<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.store(true, Ordering::Release);
                    self.1.notify_all();
                }
            }
        }
        let _on_panic = OnPanic(&self.panicked, &self.finished);
        loop {
            let index = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(slot) = self.results.get(index) else { return };
            let result = (self.piece)(index);
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
            *done += 1;
            if *done == self.results.len() {
                self.finished.notify_all();
            }
        }
    }

    /// Waits until every piece has run, or one panicked.
    fn wait_all(&self) {
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        while *done < self.results.len() && !self.panicked.load(Ordering::Acquire) {
            done = self.finished.wait(done).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Runs `pieces` pieces, piece `i` being `piece(i)`, on the calling thread
/// and on up to `helpers` jobs of the CPU pool at `priority`, and returns
/// the results in piece order.
///
/// # Panics
///
/// Again with the first panic of a piece, once no piece runs.
pub(crate) fn run_loop<T: Send>(
    priority: Priority,
    pieces: usize,
    helpers: usize,
    piece: &(dyn Fn(usize) -> T + Sync),
) -> Vec<T> {
    if pieces == 0 {
        return Vec::new();
    }
    let started = Instant::now();
    let waits = super::role() == Role::Blocking;
    let helpers = if waits { helpers.clamp(1, pieces) } else { helpers.min(pieces - 1) };
    let results = if helpers == 0 {
        (0..pieces).map(piece).collect()
    } else {
        shared_out(priority, pieces, helpers, waits, piece)
    };
    if !waits && context::is_running() && started.elapsed() > LONG_ON_THE_UI_THREAD {
        log::debug(format_args!(
            "a parallel loop ran on the UI thread for {} µs, which holds up the frame; spawn_compute \
             runs it off the UI thread",
            started.elapsed().as_micros()
        ));
    }
    results
}

fn shared_out<T: Send>(
    priority: Priority,
    pieces: usize,
    helpers: usize,
    waits: bool,
    piece: &(dyn Fn(usize) -> T + Sync),
) -> Vec<T> {
    let shared = Shared {
        piece,
        next: AtomicUsize::new(0),
        results: (0..pieces).map(|_| Mutex::new(None)).collect(),
        done: Mutex::new(0),
        finished: Condvar::new(),
        panicked: AtomicBool::new(false),
    };
    let cpu = &super::pools().cpu;
    sysapi::scope::scope(|scope| {
        for _ in 0..helpers {
            let job = scope.job(|| shared.claim());
            cpu.push(
                priority,
                (),
                false,
                Box::new(move || {
                    job.run();
                }),
            );
        }
        if waits {
            shared.wait_all();
        } else {
            shared.claim();
        }
    });
    shared
        .results
        .into_iter()
        .map(|slot| {
            slot.into_inner()
                .unwrap_or_else(PoisonError::into_inner)
                .unwrap_or_else(|| unreachable!("a piece that never ran passes its panic on first"))
        })
        .collect()
}

/// Runs a frame's `pieces` pieces at `Interactive`: on the calling thread,
/// which draws the frame, and on up to as many of the pool's threads as
/// the app may use CPUs less two (section 38.2). The caller asks for this
/// only for the activated window; the others draw on their thread alone.
pub(crate) fn frame<T: Send>(pieces: usize, piece: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let helpers = super::workers().saturating_sub(2);
    run_loop(Priority::Interactive, pieces, helpers, &piece)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::{frame, run_loop};
    use crate::Priority;
    use crate::pool::{Role, with_role};

    #[test]
    fn results_come_in_piece_order_for_any_number_of_helpers() {
        let data: Vec<f64> = (0..1000).map(|n| f64::from(n) * 0.1).collect();
        let sums = |helpers| {
            run_loop(Priority::UserInitiated, 10, helpers, &|piece| {
                data[piece * 100..(piece + 1) * 100].iter().sum::<f64>()
            })
        };
        let alone = sums(0);
        for helpers in [1, 3, 9, 20] {
            assert_eq!(sums(helpers), alone);
        }
    }

    #[test]
    fn every_piece_runs_once() {
        let counts: Vec<AtomicUsize> = (0..500).map(|_| AtomicUsize::new(0)).collect();
        run_loop(Priority::Utility, 500, 4, &|piece| {
            counts[piece].fetch_add(1, Ordering::Relaxed);
        });
        assert!(counts.iter().all(|count| count.load(Ordering::Relaxed) == 1));
    }

    #[test]
    fn a_loop_on_a_blocking_thread_runs_on_the_pool_while_it_waits() {
        let me = thread::current().id();
        let threads = with_role(Role::Blocking, Priority::Utility, || {
            run_loop(Priority::Utility, 8, 2, &|_| thread::current().id())
        });
        assert!(threads.iter().all(|thread| *thread != me));
    }

    #[test]
    fn a_piece_panic_reaches_the_loop_s_caller() {
        let caught = std::panic::catch_unwind(|| {
            run_loop(Priority::UserInitiated, 20, 3, &|piece| {
                assert!(piece != 13, "piece 13 failed");
            });
        });
        assert!(caught.is_err());
    }

    #[test]
    fn a_loop_of_no_pieces_gives_nothing() {
        assert!(run_loop(Priority::UserInitiated, 0, 4, &|piece| piece).is_empty());
        let empty = with_role(Role::Blocking, Priority::Utility, || {
            run_loop(Priority::Utility, 0, 4, &|piece| piece)
        });
        assert!(empty.is_empty());
    }

    #[test]
    fn a_frame_gives_its_pieces_in_order() {
        assert_eq!(
            frame(64, |piece| piece * 2),
            (0..64).map(|piece| piece * 2).collect::<Vec<_>>()
        );
    }
}
