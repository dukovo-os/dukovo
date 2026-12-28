// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A question to docd(8) that the person takes their time over, as a chooser
//! or an administrator's prompt is, held open by whoever waits for the
//! answer: it is asked on a thread of its own, and closes once nobody waits.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::Closer;

/// Keeps a question open, and closes it as it is dropped, whether docd was
/// reached by then or not.
#[derive(Debug, Default)]
pub(crate) struct Open(Arc<Mutex<Link>>);

/// The end of an [`Open`] that the thread has which asks.
#[derive(Clone, Debug)]
pub(crate) struct OpenLink(Arc<Mutex<Link>>);

#[derive(Debug, Default)]
enum Link {
    #[default]
    Awaited,
    There(Closer),
    /// Nobody waits any more.
    Closed,
}

fn locked(link: &Mutex<Link>) -> MutexGuard<'_, Link> {
    // Each change is one assignment.
    link.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Open {
    /// What the thread is given that asks.
    pub(crate) fn link(&self) -> OpenLink {
        OpenLink(Arc::clone(&self.0))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        *locked(&self.0) = Link::Closed;
    }
}

impl OpenLink {
    /// Has the question that `closer` closes be closed when nobody waits any
    /// more, and says whether somebody still does.
    pub(crate) fn holds(&self, closer: Closer) -> bool {
        let mut link = locked(&self.0);
        if matches!(*link, Link::Closed) {
            return false;
        }
        *link = Link::There(closer);
        true
    }

    /// Has the question stay open from now on, whoever waits, since it was
    /// answered with something that lasts: what closes it, none if nobody
    /// waits for the answer any more.
    pub(crate) fn lasts(&self) -> Option<Closer> {
        let mut link = locked(&self.0);
        if !matches!(*link, Link::There(_)) {
            return None;
        }
        match std::mem::take(&mut *link) {
            Link::There(closer) => Some(closer),
            Link::Awaited | Link::Closed => None,
        }
    }
}
