// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file call's job on the blocking pool, as a future: the app's own job,
//! under its cap, at the priority of the task that asked (section 38.2).

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::oneshot;

use crate::pool::{self, BlockingKind, JobId};

/// A queued or running job. Dropped before it starts, it is taken back
/// unrun, unless it was detached.
pub(super) struct Job<T> {
    queued: Option<JobId>,
    answer: oneshot::Receiver<T>,
}

impl<T: Send + 'static> Job<T> {
    /// Queues `work`.
    pub(super) fn start(work: impl FnOnce() -> T + Send + 'static) -> Job<T> {
        let (send, answer) = oneshot::channel();
        let job = move || {
            // A caller that dropped its future no longer waits.
            let _ = send.send(work());
        };
        let queued =
            pool::pools().blocking.push(pool::priority(), BlockingKind::App, false, Box::new(job));
        Job { queued: Some(queued), answer }
    }

    /// Lets the job run even when this is dropped: a write that was
    /// already reported as taken.
    pub(super) fn detached(mut self) -> Job<T> {
        self.queued = None;
        self
    }
}

impl<T> Future for Job<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        Pin::new(&mut self.answer).poll(context).map(|answer| {
            self.queued = None;
            // The pool runs every job it was not asked to take back.
            answer.unwrap_or_else(|_| panic!("a file's job ended without its answer"))
        })
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        if let Some(queued) = self.queued {
            pool::pools().blocking.withdraw(&[queued]);
        }
    }
}

/// Runs `work` on the blocking pool.
pub(super) fn on_pool<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Job<T> {
    Job::start(work)
}
