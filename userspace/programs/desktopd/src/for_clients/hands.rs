// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! All that a client's call has the desktop ask of the window server: to do
//! the acts that the person said yes to, named by their serial alone. The
//! commands for clients ask it of nothing else.

use std::future::Future;
use std::num::NonZeroU32;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use dukui::prelude::*;
use dukui::shell::{Acted, ShellRequest};

use super::ForClients;

/// Has the window server do the acts under `serial`.
pub(super) fn act(serial: NonZeroU32, cx: &mut ModelCx<ForClients>) {
    cx.ask_shell(ShellRequest::Act(serial.get()));
}

/// Where the window server's answer to one serial is put.
#[derive(Clone, Default)]
pub(super) struct Slot(Arc<Mutex<Heard>>);

#[derive(Default)]
struct Heard {
    outcome: Option<Acted>,
    waker: Option<Waker>,
}

impl Slot {
    fn locked(&self) -> MutexGuard<'_, Heard> {
        // Every change under the lock leaves it whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The window server answered `outcome`.
    pub(super) fn fill(&self, outcome: Acted) {
        let mut heard = self.locked();
        heard.outcome = Some(outcome);
        if let Some(waker) = heard.waker.take() {
            waker.wake();
        }
    }
}

/// The answer that a [`Slot`] gets, for a command to wait for.
pub(super) struct Outcome(pub(super) Slot);

impl Future for Outcome {
    type Output = Acted;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Acted> {
        let mut heard = self.0.locked();
        if let Some(outcome) = heard.outcome {
            return Poll::Ready(outcome);
        }
        heard.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}
