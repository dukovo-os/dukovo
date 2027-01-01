// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! authd's side of a connection to keysd(8) that never waits: authd's loop
//! polls it with the rest, and a person may take their time to touch a key.
//! What it says is checked as anybody's: each line has an end, and so does
//! the list of them.

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use keysd::protocol::{Done, LINE_MAX, Line, No, Reply, Request, Why};
use zeroize::Zeroizing;

/// The most lines of an answer that are kept: the keys of more cards than a
/// computer has readers for.
const LINES_MAX: usize = 256;

/// The most bytes read before the loop goes on to the others.
const AT_ONCE: usize = 128 * 1024;

/// A connection with a request on it.
pub(super) struct Asking {
    stream: UnixStream,
    request: Request,
    /// What is still to send.
    unsent: Zeroizing<Vec<u8>>,
    /// What came of a line that is not whole.
    heard: Zeroizing<Vec<u8>>,
    /// The answer's lines but the last.
    lines: Vec<Line>,
}

/// An answer, whole: its lines, and what came of the request.
pub(super) type Answered = Result<(Vec<Line>, Done), No>;

fn failed(why: &str) -> No {
    No::new(Why::Failed, format_args!("The service for security keys {why}. Try again"))
}

impl Asking {
    /// Connects to the socket at `path` and asks `request`.
    pub(super) fn start(path: &Path, request: Request) -> io::Result<Asking> {
        let stream = sysapi::net::connect_now(path)?;
        let (unsent, heard) = (Zeroizing::default(), Zeroizing::new(Vec::with_capacity(1024)));
        let mut asking = Asking { stream, request, unsent, heard, lines: Vec::new() };
        asking.send()?;
        Ok(asking)
    }

    /// Asks `request` next, once the one before is answered.
    pub(super) fn next(&mut self, request: Request) -> io::Result<()> {
        self.request = request;
        self.send()
    }

    /// Sends the request, as far as the socket takes it.
    fn send(&mut self) -> io::Result<()> {
        self.lines.clear();
        self.unsent = Zeroizing::new(self.request.line().as_bytes().to_vec());
        self.write()
    }

    fn write(&mut self) -> io::Result<()> {
        while !self.unsent.is_empty() {
            match self.stream.write(&self.unsent) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.unsent.drain(..n);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// What to poll it for.
    pub(super) fn waits(&self) -> (BorrowedFd<'_>, i16) {
        let write = if self.unsent.is_empty() { 0 } else { libc::POLLOUT };
        (self.stream.as_fd(), libc::POLLIN | write)
    }

    /// Goes on once it is ready: the answer, if it is whole.
    pub(super) fn go_on(&mut self) -> Option<Answered> {
        if self.write().is_err() {
            return Some(Err(failed("does not answer")));
        }
        let mut buffer = Zeroizing::new([0u8; 4096]);
        for _ in 0..AT_ONCE / buffer.len() {
            match self.stream.read(&mut buffer[..]) {
                Ok(0) => return Some(Err(failed("stopped"))),
                Ok(n) => {
                    self.heard.extend_from_slice(&buffer[..n]);
                    if let Some(answered) = self.take_lines() {
                        return Some(answered);
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return None,
                Err(_) => return Some(Err(failed("does not answer"))),
            }
        }
        None
    }

    /// Takes the whole lines of what was heard.
    fn take_lines(&mut self) -> Option<Answered> {
        while let Some(end) = self.heard.iter().position(|&byte| byte == b'\n') {
            let line: Zeroizing<Vec<u8>> = Zeroizing::new(self.heard.drain(..=end).collect());
            let reply = std::str::from_utf8(&line).ok().and_then(|line| Reply::parse(line).ok());
            match reply {
                Some(Reply::Line(Line::Insert | Line::Touch)) => {}
                Some(Reply::Line(line)) if self.lines.len() < LINES_MAX => self.lines.push(line),
                Some(Reply::No(no)) => return Some(Err(no)),
                Some(Reply::Ok(ok)) => {
                    let done = Done::parse(&self.request, &ok);
                    let lines = std::mem::take(&mut self.lines);
                    return Some(
                        done.map(|done| (lines, done))
                            .map_err(|_| failed("gave an answer that authd does not know")),
                    );
                }
                _ => return Some(Err(failed("gave an answer that authd does not know"))),
            }
        }
        (self.heard.len() > LINE_MAX)
            .then(|| Err(failed("gave an answer that authd does not know")))
    }
}
