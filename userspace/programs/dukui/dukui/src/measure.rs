// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Measuring (the feature `measure`): what a program outside the app is
//! told of each frame, and of what DukUI did for it, without changing what
//! the app does.
//!
//! The counters here, and those of the renderer, text and the platform, are
//! one set for the process, which only grow. `line.rs` writes a frame and
//! its counters as one line and reads it back; `sink.rs` sends the lines
//! to the socket `DUKUI_MEASURE` names, once the window server said that
//! the frame showed or never will. When lines are missing, look for
//! `lost=` in the next one, and in the app's log for why its socket did
//! not open.

mod line;
mod sink;
#[cfg(all(test, feature = "testing"))]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::Instant;

pub use line::{Counts, Frame, ParseError};
pub(crate) use sink::{Telling, connect};

use crate::Priority;
use crate::pool::Role;

static VIEWS: AtomicU64 = AtomicU64::new(0);
static ELEMENTS: AtomicU64 = AtomicU64::new(0);
static NODES: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);
static PICTURES: AtomicU64 = AtomicU64::new(0);
static LOCK_NS: AtomicU64 = AtomicU64::new(0);

/// The jobs of one pool: those that run now, the most that have at once,
/// and all that started.
struct Running {
    now: AtomicU64,
    most: AtomicU64,
    all: AtomicU64,
}

impl Running {
    const fn new() -> Running {
        Running { now: AtomicU64::new(0), most: AtomicU64::new(0), all: AtomicU64::new(0) }
    }
}

static URGENT: Running = Running::new();
static PATIENT: Running = Running::new();
static BLOCKING_URGENT: Running = Running::new();
static BLOCKING_PATIENT: Running = Running::new();

/// A component's view was called.
pub(crate) fn viewed() {
    VIEWS.fetch_add(1, Ordering::Relaxed);
}

/// The reconciler compared `elements` elements with the last view's.
pub(crate) fn compared(elements: u64) {
    ELEMENTS.fetch_add(elements, Ordering::Relaxed);
}

/// A node was laid out anew.
pub(crate) fn laid_out() {
    NODES.fetch_add(1, Ordering::Relaxed);
}

/// `bytes` were copied from one window buffer into another.
pub(crate) fn copied(bytes: usize) {
    COPIED.fetch_add(bytes as u64, Ordering::Relaxed);
}

/// A picture came to a widget on screen that did not show it before.
pub(crate) fn pictured() {
    PICTURES.fetch_add(1, Ordering::Relaxed);
}

/// Takes a pool's queue lock, adding to the count how long the thread
/// waited if another held it.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            let began = Instant::now();
            let guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
            let waited = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
            LOCK_NS.fetch_add(waited, Ordering::Relaxed);
            guard
        }
    }
}

/// A pool's job that runs until this is dropped.
pub(crate) struct Job(&'static Running);

impl Drop for Job {
    fn drop(&mut self) {
        self.0.now.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Counts a job of the pool `role` that starts at `priority`.
pub(crate) fn job(role: Role, priority: Priority) -> Job {
    let urgent = priority <= Priority::UserInitiated;
    let running = match (role == Role::Blocking, urgent) {
        (false, true) => &URGENT,
        (false, false) => &PATIENT,
        (true, true) => &BLOCKING_URGENT,
        (true, false) => &BLOCKING_PATIENT,
    };
    let now = running.now.fetch_add(1, Ordering::Relaxed) + 1;
    running.most.fetch_max(now, Ordering::Relaxed);
    running.all.fetch_add(1, Ordering::Relaxed);
    Job(running)
}

/// The counters as they are now.
#[must_use]
pub fn counts() -> Counts {
    let renderer = dukui_render::measure::counts();
    let (allocations, allocated) = sysapi::alloc_count::counts();
    let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
    Counts {
        views: load(&VIEWS),
        elements: load(&ELEMENTS),
        nodes: load(&NODES),
        shaped: dukui_text::measure::paragraphs_shaped(),
        glyphs: renderer.glyphs,
        pixels: renderer.pixels,
        copied: load(&COPIED) + renderer.copied + dukui_platform::measure::bytes_copied(),
        allocations,
        allocated,
        lock_ns: load(&LOCK_NS),
        urgent: load(&URGENT.most),
        patient: load(&PATIENT.most),
        blocking_urgent: load(&BLOCKING_URGENT.most),
        blocking_patient: load(&BLOCKING_PATIENT.most),
        urgent_jobs: load(&URGENT.all),
        patient_jobs: load(&PATIENT.all),
        blocking_urgent_jobs: load(&BLOCKING_URGENT.all),
        blocking_patient_jobs: load(&BLOCKING_PATIENT.all),
        pictures: load(&PICTURES),
    }
}

/// The CPUs `DUKUI_POOL_CPUS` has the pools and the renderer behave as on,
/// if it names a number above 0.
pub(crate) fn pool_cpus() -> Option<usize> {
    static CPUS: OnceLock<Option<usize>> = OnceLock::new();
    *CPUS.get_or_init(|| cpus_named(std::env::var("DUKUI_POOL_CPUS").ok().as_deref()))
}

/// Whether `DUKUI_CALLED_BY_OWN` is set: the app then takes a program of its
/// own user that connects to it for the service that brings the calls of AI
/// clients, as one that measures the calls is, and not for a second launch.
pub(crate) fn called_by_own() -> bool {
    static CALLED: OnceLock<bool> = OnceLock::new();
    *CALLED.get_or_init(|| std::env::var_os("DUKUI_CALLED_BY_OWN").is_some())
}

fn cpus_named(value: Option<&str>) -> Option<usize> {
    value?.parse().ok().filter(|&cpus| cpus > 0)
}
