// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `desktop` where sessiond runs: it asks sessiond to show the graphical
//! sign-in and ends, instead of standing in the console (desktop(1),
//! ADR 1137).
//!
//! sessiond keeps the person's desktop as a session it can lock and
//! switch, so a second desktop in a text console would be outside both.
//! The request is one line, `show`, to sessiond's socket; the answer is
//! one line, `ok ...` or `no WORDS`, as authd's are. Where the socket is
//! not there, sessiond does not run and the desktop starts as ever
//! (ADRs 0713 and 0850). If `desktop` says it cannot reach sessiond, look
//! for `sessiond` in the system's log.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use sysapi::poll;

/// sessiond's request socket (sessiond(8)).
pub const SOCKET: &str = "/system/live/sessiond/socket";

/// What `desktop` says once sessiond shows the graphical sign-in.
const SHOWS: &str = "The graphical sign-in shows on the screen.";

/// How long sessiond has to answer: it asks consoled before it does.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// The longest answer read, so that a socket that never ends its line
/// is not read for ever.
const ANSWER_MOST: usize = 512;

/// Whether sessiond runs, which its socket says.
pub fn runs(socket: &Path) -> bool {
    socket.exists()
}

/// Asks the sessiond at `socket` to show the graphical sign-in and says
/// that it does.
///
/// # Errors
///
/// Why it does not, for the person to read: sessiond's own refusal, or
/// that it could not be reached.
pub fn run(socket: &Path) -> Result<ExitCode, String> {
    show(socket)?;
    println!("{SHOWS}");
    Ok(ExitCode::SUCCESS)
}

/// Sends `show` to the sessiond at `socket` and reads its answer.
fn show(socket: &Path) -> Result<(), String> {
    let unreached =
        |err: std::io::Error| format!("sessiond at {} is not reached: {err}", socket.display());
    let mut stream = UnixStream::connect(socket).map_err(unreached)?;
    stream.write_all(b"show\n").map_err(unreached)?;
    let line = read_line(&mut stream).map_err(unreached)?;
    answer(&line)
}

/// The first line `stream` gives, without its newline, read within
/// [`ANSWER_WITHIN`] in all. Each read waits on `poll` first: a socket's
/// read timeout is not something every system takes.
fn read_line(stream: &mut UnixStream) -> io::Result<String> {
    let deadline = Instant::now() + ANSWER_WITHIN;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 128];
    while !bytes.contains(&b'\n') && bytes.len() < ANSWER_MOST {
        let left = deadline.saturating_duration_since(Instant::now());
        if !poll::wait_readable(&*stream, left)? {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "it did not answer in time"));
        }
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    let line = bytes.split(|&byte| byte == b'\n').next().unwrap_or_default();
    Ok(String::from_utf8_lossy(&line[..line.len().min(ANSWER_MOST)]).into_owned())
}

/// What sessiond's answer `line` comes to.
fn answer(line: &str) -> Result<(), String> {
    match line.split_once(' ').unwrap_or((line, "")) {
        ("ok", _) => Ok(()),
        ("no", why) if !why.is_empty() => Err(why.to_owned()),
        _ => Err(format!("sessiond answered `{line}`")),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;
    use std::thread;

    use super::*;

    /// A sessiond that answers one request with `answer`, at a socket in
    /// a folder of its own. Returns the socket's path and what the
    /// request said, once it is read.
    fn sessiond_answering(
        name: &str,
        answer: &'static str,
    ) -> (std::path::PathBuf, thread::JoinHandle<String>) {
        let folder =
            std::env::temp_dir().join(format!("windowd-handoff-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("socket");
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let served = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            request
        });
        (socket, served)
    }

    #[test]
    fn a_show_that_sessiond_allows_is_asked_with_one_line_and_says_so() {
        let (socket, served) = sessiond_answering("ok", "ok\n");
        assert!(runs(&socket));
        assert_eq!(show(&socket), Ok(()));
        assert_eq!(served.join().unwrap(), "show\n");
    }

    #[test]
    fn a_refusal_is_sessiond_s_own_words() {
        let (socket, served) = sessiond_answering("no", "no ask from a text console\n");
        assert_eq!(show(&socket), Err("ask from a text console".to_owned()));
        served.join().unwrap();
    }

    #[test]
    fn an_answer_sessiond_would_not_give_is_a_refusal_that_says_so() {
        for (line, said) in [
            ("", "sessiond answered ``"),
            ("maybe", "sessiond answered `maybe`"),
            ("no", "sessiond answered `no`"),
        ] {
            assert_eq!(answer(line), Err(said.to_owned()));
        }
        assert_eq!(answer("ok done"), Ok(()));
    }

    #[test]
    fn where_no_socket_is_there_sessiond_does_not_run() {
        let socket =
            std::env::temp_dir().join(format!("windowd-handoff-none-{}", std::process::id()));
        assert!(!runs(&socket));
        assert!(show(&socket).unwrap_err().contains("is not reached"));
    }
}
