// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ends actionsd holds: a client's connection ([`client`]), bundled's
//! ([`bundled`]) and an app's ([`app`]).
//!
//! None of them waits. The loop that owns them polls their descriptors,
//! calls `read` when one is ready to be read and `write` while
//! `wants_write`, and hands on what comes. What the other side does not
//! take yet waits in a buffer with a bound, past which it is let go.

pub mod app;
pub mod bundled;
pub mod client;

use std::fmt;
use std::io::{self, Write};

/// The most read from a connection at once.
const CHUNK: usize = 64 * 1024;

/// Why a connection is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The other side closed it.
    Ended,
    /// A read or a write failed, as this says.
    Failed(io::ErrorKind),
    /// The other side said what no connection of its kind says.
    Protocol(String),
    /// The other side left too much unread.
    Unread,
}

impl fmt::Display for Gone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Gone::Ended => f.write_str("the connection ended"),
            Gone::Failed(kind) => write!(f, "the connection failed: {kind}"),
            Gone::Protocol(why) => f.write_str(why),
            Gone::Unread => f.write_str("too much waits to be read"),
        }
    }
}

impl std::error::Error for Gone {}

/// Reads once into `buffer`: how much came, 0 when nothing waits.
fn received(read: io::Result<usize>) -> Result<usize, Gone> {
    match read {
        Ok(0) => Err(Gone::Ended),
        Ok(count) => Ok(count),
        Err(err) if retried(&err) => Ok(0),
        Err(err) => Err(Gone::Failed(err.kind())),
    }
}

fn retried(err: &io::Error) -> bool {
    matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
}

/// What waits to be written.
#[derive(Debug)]
struct Waiting {
    bytes: Vec<u8>,
    /// How much of the start of `bytes` was written already.
    sent: usize,
    /// The most that may wait.
    most: usize,
}

impl Waiting {
    fn new(most: usize) -> Waiting {
        Waiting { bytes: Vec::new(), sent: 0, most }
    }

    fn len(&self) -> usize {
        self.bytes.len() - self.sent
    }

    /// Puts `bytes` at the end, unless that is more than may wait.
    fn push(&mut self, bytes: &[u8]) -> Result<(), Gone> {
        if bytes.len() > self.most - self.len() {
            return Err(Gone::Unread);
        }
        self.bytes.drain(..self.sent);
        self.sent = 0;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    /// Writes what `to` takes now.
    fn write_to(&mut self, to: &mut impl Write) -> Result<(), Gone> {
        while self.len() > 0 {
            match to.write(&self.bytes[self.sent..]) {
                Ok(0) => return Err(Gone::Ended),
                Ok(count) => self.sent += count,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(err) => return Err(Gone::Failed(err.kind())),
            }
        }
        // A long answer's memory is not kept for the short ones.
        self.bytes = Vec::new();
        self.sent = 0;
        Ok(())
    }
}
