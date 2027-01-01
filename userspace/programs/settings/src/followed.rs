// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a service tells a page as it changes, over a connection that stays
//! open: bundled(8) of an app, notifyd(8) of its settings. So a page asks for
//! nothing again and again, and shows a change at once.
//!
//! A page follows for as long as it keeps the [`Followed`]. Where a service
//! says no more, as one that was updated or is of an older version, the page
//! hears that too, and asks as it would without this until it can follow again.

use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

/// A service tells of something, on a thread of its own, until this is dropped.
#[derive(Debug, Default)]
pub(crate) struct Followed(Arc<Mutex<Line>>);

/// What the thread and its owner share.
#[derive(Debug, Default)]
struct Line {
    /// Whether nobody hears it any more.
    is_over: bool,
    /// The connection, to end a read that waits on it.
    stream: Option<UnixStream>,
}

fn locked(line: &Mutex<Line>) -> MutexGuard<'_, Line> {
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Followed {
    fn drop(&mut self) {
        let mut line = locked(&self.0);
        line.is_over = true;
        if let Some(stream) = &line.stream {
            // One that is closed already needs no shutdown.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// Has `heard` get each thing that `next` reads of the connection that `connect`
/// makes, which waits for the next one, until `heard` returns false. The last it
/// gets is none, once nothing more comes.
///
/// # Errors
///
/// When there is no room for a thread.
pub(crate) fn follow<C, T>(
    connect: impl FnOnce() -> io::Result<(C, UnixStream)> + Send + 'static,
    next: impl Fn(&mut C) -> io::Result<T> + Send + 'static,
    mut heard: impl FnMut(Option<T>) -> bool + Send + 'static,
) -> io::Result<Followed> {
    let followed = Followed::default();
    let line = Arc::clone(&followed.0);
    thread::Builder::new().name("follows".into()).spawn(move || {
        if let Ok((mut from, stream)) = connect() {
            let is_over = {
                let mut line = locked(&line);
                line.stream = Some(stream);
                line.is_over
            };
            // Why it ends is said by the answer to the next plain question.
            while !is_over && next(&mut from).is_ok_and(|told| heard(Some(told))) {}
        }
        heard(None);
    })?;
    Ok(followed)
}
