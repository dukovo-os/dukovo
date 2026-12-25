// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A thread that follows files and tells a window what they hold: started
//! by the window's subscription ([`Following`]), it waits for a change
//! ([`Watching`]) or for somebody who calls it ([`Caller`]), and ends when
//! the subscription does.

use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use settings_file::Watched;
use sysapi::poll::{PollFd, poll};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::bell::Bell;

/// What the thread tells, as a subscription reads it.
pub(crate) struct Following<T> {
    news: UnboundedReceiver<T>,
    bell: Option<Arc<Bell>>,
}

impl<T: Send + 'static> Following<T> {
    /// Starts the thread, called `name`, which does `follow` until nobody
    /// listens. A kernel that gives no thread leaves what is followed as it
    /// was read at first.
    pub(crate) fn start(
        name: &str,
        follow: impl FnOnce(&Bell, &UnboundedSender<T>) + Send + 'static,
    ) -> Following<T> {
        let (to, news) = unbounded_channel();
        let started = Bell::new().map(Arc::new).and_then(|bell| {
            let rung = Arc::clone(&bell);
            let thread = std::thread::Builder::new().name(name.to_owned());
            thread.spawn(move || follow(&rung, &to))?;
            Ok(bell)
        });
        Following { news, bell: started.ok() }
    }
}

impl<T> futures_core::Stream for Following<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.news.poll_recv(cx)
    }
}

impl<T> Drop for Following<T> {
    fn drop(&mut self) {
        self.news.close();
        if let Some(bell) = &self.bell {
            bell.ring();
        }
    }
}

/// What calls the thread of a [`Following`], which then looks at what it
/// follows though no file changed. A copy calls the same one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Caller(Arc<Mutex<Weak<Bell>>>);

impl Caller {
    /// Calls the thread of `following` from now on.
    pub(crate) fn takes<T>(&self, following: &Following<T>) {
        let bell = following.bell.as_ref().map_or_else(Weak::new, Arc::downgrade);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = bell;
    }

    /// Calls it. One that has not begun looks at everything as it does, and
    /// one that ended has nobody to tell.
    pub(crate) fn call(&self) {
        let bell = self.0.lock().unwrap_or_else(PoisonError::into_inner).upgrade();
        if let Some(bell) = bell {
            bell.ring();
        }
    }
}

/// Why a wait of [`Watching`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Woken {
    /// A file changed.
    Changed,
    /// The time is over.
    Late,
    /// Somebody called ([`Caller`]).
    Called,
    /// Nobody listens any longer.
    Alone,
}

/// The files that the thread waits for.
pub(crate) struct Watching {
    watched: Watched,
    began: Instant,
}

impl Watching {
    /// Watches `files`, which need not be there.
    pub(crate) fn new<'a>(files: impl IntoIterator<Item = &'a Path>) -> Watching {
        Watching { watched: Watched::new(files, []), began: Instant::now() }
    }

    /// Waits until one of the files changed, until `end` if there is one, or
    /// until `bell` was rung: by somebody who calls, or because nobody hears
    /// `to`.
    pub(crate) fn wait<T>(
        &mut self,
        bell: &Bell,
        to: &UnboundedSender<T>,
        end: Option<Instant>,
    ) -> Woken {
        loop {
            let now = self.now();
            let due = self.watched.due().map(|due| Duration::from_nanos(due.saturating_sub(now)));
            let left = end.map(|end| end.saturating_duration_since(Instant::now()));
            let mut fds = [
                PollFd::new(bell.fd(), libc::POLLIN),
                PollFd::optional(self.watched.waited_on(), libc::POLLIN),
            ];
            // A signal is no news: the files are asked all the same.
            let _ = poll(&mut fds, due.into_iter().chain(left).min());
            let is_rung = fds[0].revents() != 0;
            if is_rung {
                bell.heard();
            }
            if to.is_closed() {
                return Woken::Alone;
            }
            if is_rung {
                return Woken::Called;
            }
            if !self.watched.changed(self.now()).is_empty() {
                return Woken::Changed;
            }
            if end.is_some_and(|end| Instant::now() >= end) {
                return Woken::Late;
            }
        }
    }

    /// Reads `file`, one of those that are watched. [`Watching::wait`] tells
    /// when it holds something else than this.
    pub(crate) fn text(&mut self, file: &Path) -> Option<&str> {
        self.watched.look();
        self.watched.text(file)
    }

    fn now(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_file_that_goes_back_to_what_it_held_before_it_was_read_is_told_of() {
        let scratch = Scratch::new();
        let file = std::path::PathBuf::from(scratch.path("views.json"));
        std::fs::write(&file, "one").unwrap();
        let mut watching = Watching::new([file.as_path()]);
        std::fs::write(&file, "two").unwrap();
        assert_eq!(watching.text(&file), Some("two"));
        std::fs::write(&file, "one").unwrap();
        let (bell, (to, _news)) = (Bell::new().unwrap(), unbounded_channel::<()>());
        let end = Instant::now() + Duration::from_secs(20);
        assert_eq!(watching.wait(&bell, &to, Some(end)), Woken::Changed);
        assert_eq!(watching.text(&file), Some("one"));
    }
}
