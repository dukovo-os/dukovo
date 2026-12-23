// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The socket the frames' lines go to. Sending never waits: a line that does
//! not fit is counted, and the next that does says how many were lost.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::{Counts, Frame, counts};
use crate::log;
use crate::render::Record;

/// The frames committed and not yet shown that a window keeps counters for,
/// as many as its timeline keeps.
const WAITING: usize = 256;

/// The process's sink.
static SINK: OnceLock<Mutex<Sink>> = OnceLock::new();

/// Connects, once, to the socket `DUKUI_MEASURE` names, if it names one.
pub(crate) fn connect() {
    SINK.get_or_init(|| Mutex::new(Sink::open(std::env::var_os("DUKUI_MEASURE").as_deref())));
}

/// Where the lines go.
#[derive(Debug, Default)]
pub(super) struct Sink {
    /// None where no socket was named, or it went away.
    stream: Option<UnixStream>,
    /// The rest of a line that fitted only in part.
    unsent: Vec<u8>,
    lost: u64,
}

impl Sink {
    /// A sink to the Unix stream socket at `path`; with none, or where it
    /// cannot be reached, one that sends nothing.
    pub(super) fn open(path: Option<&OsStr>) -> Sink {
        let Some(path) = path.filter(|path| !path.is_empty()) else { return Sink::default() };
        let connected = UnixStream::connect(Path::new(path)).and_then(|stream| {
            stream.set_nonblocking(true)?;
            Ok(stream)
        });
        match connected {
            Ok(stream) => Sink { stream: Some(stream), ..Sink::default() },
            Err(error) => {
                log::info(format_args!(
                    "the frames are not measured: {} does not open: {error}",
                    Path::new(path).display()
                ));
                Sink::default()
            }
        }
    }

    /// Whether lines still go anywhere.
    #[cfg(all(test, feature = "testing"))]
    pub(super) fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    /// Sends `frame`'s line, with the count of the lines lost before it.
    pub(super) fn send(&mut self, frame: &Frame) {
        let Some(stream) = &mut self.stream else { return };
        let sent = write_some(stream, &self.unsent).and_then(|written| {
            self.unsent.drain(..written);
            if !self.unsent.is_empty() {
                return Ok(false);
            }
            let mut line = Frame { lost: self.lost, ..*frame }.to_string().into_bytes();
            line.push(b'\n');
            let written = write_some(stream, &line)?;
            if written > 0 {
                self.unsent.extend_from_slice(&line[written..]);
            }
            Ok(written > 0)
        });
        match sent {
            Ok(true) => self.lost = 0,
            Ok(false) => self.lost += 1,
            // The reader went: the app goes on without it.
            Err(_) => self.stream = None,
        }
    }
}

/// Writes as much of `bytes` as fits now, and returns how much that was.
fn write_some(stream: &mut UnixStream, bytes: &[u8]) -> io::Result<usize> {
    let mut written = 0;
    while written < bytes.len() {
        match stream.write(&bytes[written..]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(count) => written += count,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(written)
}

/// A window's committed frames that have not shown, each with the counters
/// read when it was committed.
#[derive(Debug, Default)]
pub(crate) struct Telling {
    waiting: VecDeque<(u64, Counts)>,
}

impl Telling {
    /// The frame `record` of `window` was committed. One that never shows
    /// is told at once.
    pub(crate) fn committed(&mut self, window: u32, record: &Record) {
        if SINK.get().is_none() {
            return;
        }
        if self.waiting.len() == WAITING {
            self.waiting.pop_front();
        }
        self.waiting.push_back((record.number, counts()));
        if record.discarded {
            self.told(window, record);
        }
    }

    /// The window server said what became of `record`: its line goes out.
    pub(crate) fn told(&mut self, window: u32, record: &Record) {
        let Some(sink) = SINK.get() else { return };
        let Some(at) = self.waiting.iter().position(|(number, _)| *number == record.number) else {
            return;
        };
        let Some((_, counts)) = self.waiting.remove(at) else { return };
        let frame = Frame { window, record: *record, counts, lost: 0 };
        sink.lock().unwrap_or_else(PoisonError::into_inner).send(&frame);
    }
}
