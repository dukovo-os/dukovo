// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread of a connection, which reads and writes its socket.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use dukui_platform::{EventLoop, Source, Waker};

use super::{Carrier, Ear, LAST_WITHIN, Link, Mail, Over};

/// How much is read at once.
const AT_ONCE: usize = 64 << 10;

impl Link {
    /// The connection `stream`, which wakes the app's loop with `app` when
    /// something was heard on it.
    ///
    /// # Errors
    ///
    /// When there is no descriptor or no thread for it.
    pub(crate) fn open(stream: UnixStream, app: Waker) -> io::Result<Link> {
        stream.set_nonblocking(true)?;
        let mut events = EventLoop::new()?;
        let (mail, nudge) = (Mail::new(app), events.waker());
        let to = Arc::clone(&mail);
        let thread = thread::Builder::new().name("clients".into()).spawn(move || {
            to.end(match carry(&stream, &mut events, &to) {
                Ok(()) => Over::HungUp,
                Err(why) => Over::Fault(why),
            });
        })?;
        Ok(Link { mail, carrier: Some(Carrier { thread, nudge }) })
    }
}

/// Reads and writes `stream` until it is over: the service hung up, or the
/// app let it go.
///
/// # Errors
///
/// Why it cannot go on.
fn carry(stream: &UnixStream, events: &mut EventLoop, mail: &Mail) -> Result<(), String> {
    let mut ear = Ear::default();
    let mut bytes = vec![0; AT_ONCE];
    let (mut writing, mut written) = (Vec::new(), 0);
    let mut until = None;
    loop {
        let reads = {
            let mut waiting = mail.locked();
            if waiting.over.is_some() {
                return Ok(());
            }
            if written == writing.len() {
                writing = std::mem::take(&mut waiting.to_write);
                written = 0;
            }
            if waiting.let_go {
                until.get_or_insert_with(|| Instant::now() + LAST_WITHIN);
            }
            waiting.has_room() && !waiting.let_go
        };
        let writes = written < writing.len();
        if until.is_some_and(|until| !writes || until <= Instant::now()) {
            return Ok(());
        }
        let fd = stream.as_fd();
        let mut source = match (reads, writes) {
            (true, true) => Some(Source::read_write(fd)),
            (true, false) => Some(Source::read(fd)),
            (false, true) => Some(Source::write(fd)),
            (false, false) => None,
        };
        events.wait(source.as_mut_slice(), until).map_err(|error| error.to_string())?;
        let Some(source) = source else { continue };
        if source.readable() {
            let mut from = stream;
            match from.read(&mut bytes) {
                Ok(0) => return Ok(()),
                Ok(came) => {
                    let heard = ear.hear(&bytes[..came])?;
                    mail.put(&ear, heard, came);
                }
                Err(error) => passes(&error)?,
            }
        }
        if source.writable() && writes {
            let mut to = stream;
            match to.write(&writing[written..]) {
                Ok(went) => {
                    written += went;
                    mail.locked().unwritten -= went;
                }
                Err(error) if error.kind() == ErrorKind::BrokenPipe => return Ok(()),
                Err(error) => passes(&error)?,
            }
        }
    }
}

/// Whether `error` only says to try again.
fn passes(error: &io::Error) -> Result<(), String> {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::Interrupted => Ok(()),
        _ => Err(error.to_string()),
    }
}
