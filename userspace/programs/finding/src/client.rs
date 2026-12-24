// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking findd(8).

use std::io::{self, BufReader};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use file_work::lines;
use sysapi::deadline::Deadline;

use crate::ask::{Answered, Ask, Asked, Hello, VERSION};

/// How long findd has to say hello. The first program that connects starts
/// it.
const STARTS: Duration = Duration::from_secs(5);

/// The socket of the findd of this person.
#[must_use]
pub fn socket(uid: u32) -> PathBuf {
    format!("/system/live/authd/files/{uid}/find").into()
}

/// The end of a connection that asks.
#[derive(Debug)]
pub struct Asks {
    stream: UnixStream,
    last: u32,
}

/// The end that hears the answers.
#[derive(Debug)]
pub struct Answers {
    stream: BufReader<UnixStream>,
}

/// Connects to the findd at `socket`, and waits until it says hello. The
/// two ends may be used on two threads: one that waits for answers while a
/// person goes on typing.
///
/// # Errors
///
/// What connecting fails with, and when what is there is no findd of this
/// version or does not say so within a few seconds.
pub fn connect(socket: &Path) -> io::Result<(Asks, Answers)> {
    let stream = UnixStream::connect(socket)?;
    let hello = {
        let mut waits = Deadline::new(&stream, STARTS)?;
        lines::write(&mut waits, &Hello { version: VERSION })?;
        // Nothing comes after it before something is asked.
        lines::read(&mut BufReader::new(waits))?
    };
    stream.set_nonblocking(false)?;
    match hello {
        Some(Hello { version: VERSION }) => {
            let answers = Answers { stream: BufReader::new(stream.try_clone()?) };
            Ok((Asks { stream, last: 0 }, answers))
        }
        Some(_) => Err(io::Error::new(io::ErrorKind::Unsupported, "another version of findd")),
        None => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

impl Asks {
    /// Asks, and returns the number that the answers will have.
    ///
    /// # Errors
    ///
    /// What writing fails with: the connection is over.
    pub fn ask(&mut self, ask: Ask) -> io::Result<u32> {
        self.last = self.last.wrapping_add(1);
        lines::write(&mut self.stream, &Asked { id: self.last, ask })?;
        Ok(self.last)
    }

    /// Ends the connection, for the other end too.
    pub fn close(&self) {
        // One that is over already is what is wanted.
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

impl Answers {
    /// Whether some of the next answer was read already. Else it is there
    /// once the descriptor can be read.
    #[must_use]
    pub fn has_more(&self) -> bool {
        !self.stream.buffer().is_empty()
    }
}

impl AsFd for Answers {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.get_ref().as_fd()
    }
}

/// Each waits for the next answer. There is none at the end of the
/// connection, and an error for a line that is no answer.
impl Iterator for Answers {
    type Item = io::Result<Answered>;

    fn next(&mut self) -> Option<io::Result<Answered>> {
        lines::read(&mut self.stream).transpose()
    }
}
