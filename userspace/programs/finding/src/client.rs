// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking findd(8).

use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use file_work::lines;

use crate::ask::{Answered, Ask, Asked, Hello, VERSION};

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
/// version.
pub fn connect(socket: &Path) -> io::Result<(Asks, Answers)> {
    let mut stream = UnixStream::connect(socket)?;
    lines::write(&mut stream, &Hello { version: VERSION })?;
    let mut answers = Answers { stream: BufReader::new(stream.try_clone()?) };
    match lines::read(&mut answers.stream)? {
        Some(Hello { version: VERSION }) => Ok((Asks { stream, last: 0 }, answers)),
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

/// Each waits for the next answer. There is none at the end of the
/// connection, and an error for a line that is no answer.
impl Iterator for Answers {
    type Item = io::Result<Answered>;

    fn next(&mut self) -> Option<io::Result<Answered>> {
        lines::read(&mut self.stream).transpose()
    }
}
