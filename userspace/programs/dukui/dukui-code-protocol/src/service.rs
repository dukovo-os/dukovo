// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app and coded(8) tell each other: single bytes.
//!
//! An app connects to [`SOCKET`] and writes [`ASK`]. coded answers with one
//! byte: [`STARTED`], with the app's end of the socket to a parser beside
//! it, or [`BUSY`]. The app keeps the connection for as long as it wants the
//! parser, which goes with it. An app whose parser ended asks again on the
//! same connection.

use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use sysapi::deadline::Deadline;

use crate::Malformed;

/// Where coded listens. Spark holds the socket and starts coded when
/// somebody connects.
pub const SOCKET: &str = "/system/live/coded/socket";

/// Asks for a parser, instead of the one the app had if it had one.
pub const ASK: u8 = b'?';

/// The app has a parser.
pub const STARTED: u8 = b'+';

/// It has none now: its parsers ended too often in the last minute, or there
/// are as many as may be. It may ask again after a minute.
pub const BUSY: u8 = b'-';

/// Asks the coded at the other end of `service` for a parser, and waits for
/// it as long as `patience`. None when it is [`BUSY`].
///
/// # Errors
///
/// What the connection fails with; `ErrorKind::TimedOut` when no answer
/// comes, `ErrorKind::InvalidData` for another answer than there is.
pub fn ask(mut patience: Deadline<'_>) -> io::Result<Option<UnixStream>> {
    patience.write_all(&[ASK])?;
    let (mut answer, mut beside) = ([0], Vec::<OwnedFd>::new());
    if patience.receive_with_fds(&mut answer, &mut beside, 1)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    match (answer[0], beside.pop()) {
        (STARTED, Some(parser)) => Ok(Some(UnixStream::from(parser))),
        (BUSY, None) => Ok(None),
        _ => Err(Malformed.into()),
    }
}
