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
//! A helper gives its place back between pieces when a more urgent job
//! waits for it, and the loop's own thread finishes what is left.
//! Results land in piece order, so they are the same bits however many
//! threads took part. A loop on a blocking thread claims nothing: its
//! pieces run on the CPU pool while it waits (section 38.3).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{CpuRules, Engine, JobId, Role};
use dukui_render::tuning::tuned;

use crate::{Priority, context, log};

/// A loop on the UI thread longer than this holds up the frame.
const LONG_ON_THE_UI_THREAD: Duration = Duration::from_millis(2);

/// One loop's pieces, their results and who waits for them.
struct Pieces<'a, T> {
    piece: &'a (dyn Fn(usize) -> T + Sync),
    next: AtomicUsize,
    results: Vec<Mutex<Option<T>>>,
    done: Mutex<usize>,
    finished: Condvar,
    /// A piece panicked: a thread waiting for every piece stops waiting.
    panicked: AtomicBool,
}

impl<T> Pieces<'_, T> {
    /// Claims and runs pieces until the counter passes the last, or, for
    /// a helper (`gives_way` set), until a more urgent job waits for its
    /// place.
    fn claim(&self, gives_way: Option<(&Engine<CpuRules>, Priority)>) {
        struct OnPanic<'s, 'a, T>(&'s Pieces<'a, T>);
        impl<T> Drop for OnPanic<'_, '_, T> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    // Under `done`'s lock, so a thread in `wait_all`
                    // either sees the flag or is waiting for this wake.
                    let _done = self.0.done.lock().unwrap_or_else(PoisonError::into_inner);
                    self.0.panicked.store(true, Ordering::Release);
                    self.0.finished.notify_all();
                }
            }
        }
        let _on_panic = OnPanic(self);
        loop {
            if gives_way.is_some_and(|(cpu, priority)| cpu.gives_way(priority)) {
                return;
            }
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

/// The helpers of a loop, which leave the pool's queue with it.
struct Withdrawn<'a> {
    cpu: &'a Engine<CpuRules>,
    helpers: Vec<JobId>,
}

impl Drop for Withdrawn<'_> {
    fn drop(&mut self) {
        self.cpu.withdraw(&self.helpers);
    }
}

fn shared_out<T: Send>(
    priority: Priority,
    pieces: usize,
    helpers: usize,
    waits: bool,
    piece: &(dyn Fn(usize) -> T + Sync),
) -> Vec<T> {
    let shared = Pieces {
        piece,
        next: AtomicUsize::new(0),
        results: (0..pieces).map(|_| Mutex::new(None)).collect(),
        done: Mutex::new(0),
        finished: Condvar::new(),
        panicked: AtomicBool::new(false),
    };
    let cpu = &super::pools().cpu;
    let pieces = &shared;
    sysapi::scope::scope(|scope| {
        let helpers: Vec<_> = (0..helpers)
            .map(|_| {
                // A helper of a loop whose thread waits never gives way:
                // nothing else would run the pieces it leaves.
                let gives_way = (!waits).then_some((&**cpu, priority));
                let job = scope.job(move || pieces.claim(gives_way));
                cpu.push(
                    priority,
                    (),
                    false,
                    Box::new(move || {
                        job.run();
                    }),
                )
            })
            .collect();
        // Withdrawn even when the caller's own piece panics, which would
        // otherwise wait here for helpers still queued behind other work.
        let _withdrawn = Withdrawn { cpu, helpers };
        if waits {
            shared.wait_all();
        } else {
            shared.claim(None);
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

/// Runs `work`, which computes, on the CPU pool while this blocking thread
/// waits for it. A thread that is no blocking one runs it itself.
///
/// # Panics
///
/// As `work` does.
pub(crate) fn compute<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let work = Mutex::new(Some(work));
    let mut done = run_loop(super::priority(), 1, 1, &|_| {
        let work = work.lock().unwrap_or_else(PoisonError::into_inner).take();
        work.map(|work| work())
    });
    done.pop().flatten().unwrap_or_else(|| unreachable!("the one piece runs once"))
}

/// Runs a frame's `pieces` pieces at `Interactive` on at most as many
/// threads as the app may use CPUs less two, the calling thread (which
/// draws the frame) counted: on four CPUs, that thread and one helper
/// (section 38.2). The caller asks for this only for the activated
/// window; the others draw on their thread alone.
pub(crate) fn frame<T: Send>(pieces: usize, piece: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = super::workers().saturating_sub(2);
    let threads = usize::try_from(tuned("threads", threads as u64)).unwrap_or(threads);
    let helpers = threads.saturating_sub(1);
    run_loop(Priority::Interactive, pieces, helpers, &piece)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::{compute, frame, run_loop};
    use crate::Priority;
    use crate::pool::{Role, with_role, with_workers};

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
    fn work_that_computes_leaves_a_blocking_thread_and_no_other() {
        let me = thread::current().id();
        let other = || compute(|| thread::current().id());
        assert_eq!(other(), me);
        assert_ne!(with_role(Role::Blocking, Priority::Utility, other), me);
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
    fn a_piece_panic_reaches_a_loop_waiting_on_a_blocking_thread() {
        // Many rounds: a panic's wake that the waiting thread could miss
        // would hang one of them.
        for _ in 0..100 {
            let caught = std::panic::catch_unwind(|| {
                with_role(Role::Blocking, Priority::Utility, || {
                    run_loop(Priority::Utility, 4, 2, &|piece| {
                        assert!(piece != 0, "piece 0 failed");
                    });
                });
            });
            assert!(caught.is_err());
        }
    }

    #[test]
    fn a_frame_gives_its_pieces_in_order() {
        assert_eq!(
            frame(64, |piece| piece * 2),
            (0..64).map(|piece| piece * 2).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_frame_runs_on_at_most_the_cpus_less_two() {
        for (workers, most) in [(4, 2), (6, 4), (2, 1)] {
            let threads = with_workers(workers, || {
                frame(32, |_| {
                    thread::sleep(Duration::from_millis(1));
                    thread::current().id()
                })
            });
            let distinct: HashSet<_> = threads.into_iter().collect();
            assert!(distinct.len() <= most, "{workers} workers: {} threads", distinct.len());
        }
    }
}
