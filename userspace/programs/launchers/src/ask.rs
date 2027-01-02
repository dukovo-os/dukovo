// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking bundled(8) for one thing and waiting for the answer: what
//! [`crate::openers::ask`] and [`crate::added`] share.

use std::io::{self, BufRead, BufReader};
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use sysapi::deadline::Deadline;
use sysapi::net::send_with_fds;

/// Where bundled answers.
pub const SOCKET: &str = "/system/live/bundled/socket";

/// How long bundled has to answer.
const WAIT: Duration = Duration::from_secs(10);

/// The longest line of an answer that is one line.
const LINE_MOST: u64 = 4096;

/// The answer to `request`, which goes with `files`, of the bundled at the
/// other end of `stream`.
pub(crate) fn asked<'a>(
    stream: &'a UnixStream,
    request: &str,
    files: &[BorrowedFd<'_>],
) -> io::Result<BufReader<Deadline<'a>>> {
    // A new connection has room for the one line.
    send_with_fds(stream, request.as_bytes(), files)?;
    Ok(BufReader::new(Deadline::each(stream, WAIT)?))
}

/// Takes the one line of `answer`, `ok` or `error` with why.
pub(crate) fn done(answer: impl BufRead) -> io::Result<()> {
    let mut line = String::new();
    answer.take(LINE_MOST).read_line(&mut line)?;
    let line = line.trim_end_matches('\n');
    match line.split_once(' ').unwrap_or((line, "")) {
        ("ok", _) => Ok(()),
        ("error", why) => Err(io::Error::other(why.to_owned())),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::thread;

    /// The socket of a bundled that answers one request with `answer`, and
    /// the thread that gives the request.
    pub fn bundled(name: &str, answer: Vec<u8>) -> (PathBuf, thread::JoinHandle<String>) {
        let socket = format!("launchers-{name}-{}.socket", std::process::id());
        let socket = std::env::temp_dir().join(socket);
        // One that a test of before left is in the way.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let heard = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            stream.write_all(&answer).unwrap();
            line
        });
        (socket, heard)
    }
}
