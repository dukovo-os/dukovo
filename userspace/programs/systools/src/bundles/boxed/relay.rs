// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! bundled's socket in a box, which the box's runner serves: it finds a
//! bundle to run, and nothing else.
//!
//! bundled(8) takes whoever connects for the person, who installs, removes
//! and allows. So the box has a socket of the runner's at bundled's place.
//! A line that asks which bundle a command is ([`Request::Run`]) goes to
//! bundled as the runner writes it anew, and bundled's answers come back as
//! they are; any other is refused here.
//!
//! Nothing is taken from the socket until [`Served::open`], once the box is
//! built, for the reason that `keyring.rs` gives: a connection taken while
//! the runner keeps spare slots could land in one of them.
//!
//! When a command of a bundle's is not found in a box although it runs
//! outside, `bundle info` in the box shows what the relay answers.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use sysapi::deadline::Deadline;

use super::super::protocol::{Answer, LINE_MAX, Request, SOCKET};
use super::OUTSIDE;

/// How long one question may take from its first byte to its last answer.
/// bundled looks a bundle up in its own state.
const WITHIN: Duration = Duration::from_secs(10);

/// How long the relay leaves the socket alone after a connection that it could
/// not take, so that one failure after another costs no processor.
const PAUSE: Duration = Duration::from_millis(100);

/// The most bytes of the answers to one question: a bundle, or a few
/// lines of one, and what the person said of it.
const ANSWERS_MOST: u64 = 1 << 20;

/// The relay of one run. Its thread ends with the runner.
pub(super) struct Served {
    open: Sender<()>,
}

impl Served {
    /// Takes connections from here on.
    pub(super) fn open(&self) {
        // A thread that is gone takes none.
        let _ = self.open.send(());
    }
}

/// Serves the socket in `folder`, which the box's view has at the place of
/// bundled's.
///
/// # Errors
///
/// Why it cannot be served.
pub(super) fn serve(folder: &str) -> Result<Served, String> {
    let name = SOCKET.rsplit('/').next().unwrap_or(SOCKET);
    let path = format!("{folder}/{name}");
    let listener = UnixListener::bind(&path).map_err(|err| format!("{path}: {err}"))?;
    let (open, opened) = mpsc::channel();
    let serves = move || {
        if opened.recv().is_err() {
            return;
        }
        takes(listener.incoming(), |stream| {
            // Who asked hears nothing, as when bundled is away.
            let _ = answer(&stream, SOCKET);
        });
    };
    std::thread::Builder::new()
        .name("relay".into())
        .spawn(serves)
        .map_err(|err| format!("the box's relay: {err}"))?;
    Ok(Served { open })
}

/// Has `answers` answer each of `connections`, one at a time: a question takes
/// a moment, and a program that asks many holds up no one but its box. One
/// that cannot be taken, as when a program in the box went away or the runner
/// has no file to spare, costs that one alone.
fn takes(
    connections: impl Iterator<Item = std::io::Result<UnixStream>>,
    mut answers: impl FnMut(UnixStream),
) {
    for connection in connections {
        match connection {
            Ok(stream) => answers(stream),
            Err(_) => std::thread::sleep(PAUSE),
        }
    }
}

/// Answers one connection, from the bundled that listens at `socket`.
fn answer(stream: &UnixStream, socket: &str) -> std::io::Result<()> {
    let mut asked = Deadline::new(stream, WITHIN)?;
    let mut line = Vec::new();
    BufReader::new((&mut asked).take(LINE_MAX as u64 + 1)).read_until(b'\n', &mut line)?;
    let Some(request) = passed(&line) else {
        return asked.write_all(&Answer::Error(OUTSIDE.into()).bytes());
    };
    let bundled = UnixStream::connect(socket)?;
    let mut bundled = Deadline::new(&bundled, WITHIN)?;
    bundled.write_all(request.line().as_bytes())?;
    std::io::copy(&mut bundled.take(ANSWERS_MOST), &mut asked)?;
    Ok(())
}

/// The request of `line`, if a box may make it.
fn passed(line: &[u8]) -> Option<Request> {
    let line = std::str::from_utf8(line).ok()?.strip_suffix('\n')?;
    Request::read(line).ok().filter(|request| matches!(request, Request::Run { .. }))
}

#[cfg(test)]
mod tests {
    use super::super::super::protocol::Find;
    use super::*;

    #[test]
    fn a_box_asks_bundled_for_a_bundle_to_run_and_for_nothing_else() {
        let run = Request::Run { find: Find::Command("git".into()) };
        assert_eq!(passed(run.line().as_bytes()), Some(run));
        for request in [
            Request::List,
            Request::Info { id: "org.example.notes".into(), json: false },
            Request::Remove { id: "org.example.notes".into(), everyone: false, purge: false },
            Request::Revoke { id: "org.example.notes".into(), permission: "display".into() },
            Request::Watch { id: "org.example.notes".into() },
            Request::AddOns,
        ] {
            assert_eq!(passed(request.line().as_bytes()), None, "{request:?}");
        }
        assert_eq!(passed(b"run"), None);
        assert_eq!(passed(b"\xff\n"), None);
    }

    #[test]
    fn a_connection_that_cannot_be_taken_ends_nothing_for_the_next() {
        let (stream, _other) = UnixStream::pair().unwrap();
        let mut answered = 0;
        takes([Err(std::io::ErrorKind::Other.into()), Ok(stream)].into_iter(), |_| answered += 1);
        assert_eq!(answered, 1);
    }

    #[test]
    fn what_is_refused_never_reaches_bundled() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (&theirs).write_all(Request::List.line().as_bytes()).unwrap();
        // No bundled listens there, which only a request that passes finds.
        answer(&ours, "/nonexistent/socket").unwrap();
        drop(ours);
        let said = Answer::read(&mut BufReader::new(&theirs)).unwrap();
        assert_eq!(said, Some(Answer::Error(OUTSIDE.into())));
    }
}
