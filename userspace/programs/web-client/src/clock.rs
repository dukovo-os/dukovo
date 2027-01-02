// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The time, and waiting for it: the machine's own, or the counted time of
//! recorded answers, in which a wait is over at once and only the count goes
//! on, so that a test of a slow server is a fast one.

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use tokio::time::Instant;

/// Tells the time and waits.
#[derive(Clone)]
pub(crate) enum Clock {
    /// The machine's.
    Machine,
    /// One that only waits move on, by this much so far.
    #[cfg(feature = "testing")]
    Counted(Arc<Mutex<Duration>>),
}

impl Clock {
    /// The time now.
    pub(crate) fn now(&self) -> SystemTime {
        match self {
            Clock::Machine => SystemTime::now(),
            #[cfg(feature = "testing")]
            Clock::Counted(_) => SystemTime::now() + self.counted(),
        }
    }

    /// A moment to measure from. Nobody sets this clock back, and it stands
    /// still while the computer sleeps.
    pub(crate) fn steady(&self) -> Instant {
        match self {
            Clock::Machine => Instant::now(),
            #[cfg(feature = "testing")]
            Clock::Counted(_) => Instant::now() + self.counted(),
        }
    }

    /// How long this clock's waits were together, none for the machine's.
    #[cfg(feature = "testing")]
    fn counted(&self) -> Duration {
        match self {
            Clock::Machine => Duration::ZERO,
            Clock::Counted(waited) => *waited.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// Waits for `length`.
    pub(crate) async fn sleep(&self, length: Duration) {
        match self {
            Clock::Machine => tokio::time::sleep(length).await,
            #[cfg(feature = "testing")]
            Clock::Counted(waited) => {
                *waited.lock().unwrap_or_else(PoisonError::into_inner) += length;
            }
        }
    }

    /// What `work` gives, or nothing if `limit` went by without a beat of
    /// `pulse`.
    pub(crate) async fn within<T>(
        &self,
        limit: Duration,
        pulse: &Pulse,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        match self {
            Clock::Machine => {
                pulse.beat();
                let mut work = pin!(work);
                loop {
                    let until = pulse.last() + limit;
                    if let Ok(done) = tokio::time::timeout_at(until, work.as_mut()).await {
                        return Some(done);
                    }
                    // It may have beaten since the limit was set.
                    if pulse.last() + limit <= Instant::now() {
                        return None;
                    }
                }
            }
            #[cfg(feature = "testing")]
            Clock::Counted(_) => {
                let before = self.counted();
                let done = work.await;
                (self.counted() - before <= limit).then_some(done)
            }
        }
    }
}

/// When the last byte went out or came in.
#[derive(Clone)]
pub(crate) struct Pulse(Arc<Mutex<Instant>>);

impl Pulse {
    pub(crate) fn new() -> Pulse {
        Pulse(Arc::new(Mutex::new(Instant::now())))
    }

    /// A byte went out or came in.
    pub(crate) fn beat(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn last(&self) -> Instant {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
