// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop's wait on macOS and Windows: the thread parks until a
//! [`Waker`] rings or the deadline passes. There are no descriptors to
//! wait for: what a developer's computer has for an app comes from other
//! threads, each with a waker.

use std::convert::Infallible;
use std::io;
use std::marker::PhantomData;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Instant;

use super::Source;
use crate::Interest;

/// What the loop waits on, of which there is none here.
#[derive(Clone, Copy, Debug)]
pub struct Descriptor<'fd>(Infallible, PhantomData<&'fd ()>);

/// Whether the loop was woken since its last wait, and what its thread
/// parks on.
#[derive(Debug, Default)]
struct Rung {
    rung: Mutex<bool>,
    told: Condvar,
}

/// Wakes the UI thread's loop from any thread.
#[derive(Clone, Debug)]
pub struct Waker {
    rung: Arc<Rung>,
}

impl Waker {
    /// Wakes the loop: its next wait, or the one going on, ends with
    /// [`Woke::woken`](super::Woke::woken). Never blocks for longer than
    /// the loop takes to look.
    pub fn wake(&self) {
        *self.rung.rung.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.rung.told.notify_one();
    }
}

/// What wakes the loop.
#[derive(Debug)]
pub(super) struct Bell {
    waker: Waker,
}

impl Bell {
    #[expect(clippy::unnecessary_wraps, reason = "the wait of the other systems needs a pipe")]
    pub(super) fn new() -> io::Result<Bell> {
        Ok(Bell { waker: Waker { rung: Arc::default() } })
    }

    pub(super) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Waits until `deadline` for a wake, and returns whether one came.
    /// `first` and `sources` are always empty: no [`Descriptor`] can be
    /// made.
    #[expect(clippy::unnecessary_wraps, reason = "the wait of the other systems can fail")]
    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "the other systems keep the room they used"
    )]
    pub(super) fn wait(
        &mut self,
        _first: Option<(Descriptor<'_>, Interest)>,
        _sources: &mut [Source<'_>],
        deadline: Option<Instant>,
    ) -> io::Result<(bool, (bool, bool))> {
        let Rung { rung, told } = &*self.waker.rung;
        let mut rung = rung.lock().unwrap_or_else(PoisonError::into_inner);
        while !*rung {
            rung = match deadline.map(|at| at.saturating_duration_since(Instant::now())) {
                None => told.wait(rung).unwrap_or_else(PoisonError::into_inner),
                Some(left) if left.is_zero() => break,
                Some(left) => {
                    told.wait_timeout(rung, left).unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
        Ok((std::mem::take(&mut *rung), (false, false)))
    }
}
