// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd's link to bundled(8) for the permissions of apps
//! ([`manifest::bundle::permissions::at_use`], ADR 1270).
//!
//! A screen session's alone has one: bundled takes no other. While it is
//! away it is tried again with longer and longer waits, and no app is given
//! or asked for anything. `log desktop windowd` says once why it was lost.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use manifest::bundle::permissions::at_use::{Ask, LINE_MAX, LINK, Told};
use sysapi::net::connect_now;

use super::Permissions;
use crate::log;

/// Where bundled answers.
const SOCKET: &str = "/system/live/bundled/socket";

/// How long after a link that said nothing the next is made, and how long
/// at the most after several.
const RETRY_NS: u64 = 1_000_000_000;
const RETRY_MOST_NS: u64 = 60_000_000_000;

/// The link to bundled.
#[derive(Debug)]
pub struct Link {
    socket: PathBuf,
    stream: Option<UnixStream>,
    /// What was read of the next line.
    pending: Vec<u8>,
    /// When bundled is tried next, on the monotonic clock, while there is no
    /// link.
    retry_at: u64,
    /// How long after a try that fails the next one is.
    retry_in: u64,
}

impl Link {
    /// No link yet: the first try is due at once.
    pub fn new() -> Link {
        Link::at(SOCKET.into())
    }

    /// As [`Link::new`], with bundled's socket at `socket`.
    fn at(socket: PathBuf) -> Link {
        Link { socket, stream: None, pending: Vec::new(), retry_at: 0, retry_in: RETRY_NS }
    }

    /// The descriptor to wait on until it can be read, while there is a
    /// link.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// When bundled is tried next, while there is no link.
    pub fn due(&self) -> Option<u64> {
        self.stream.is_none().then_some(self.retry_at)
    }

    /// Makes the link at `now_ns` if that is due, and says what `of` has to
    /// say.
    pub fn tick(&mut self, now_ns: u64, of: &mut Permissions) {
        if self.due().is_some_and(|due| due <= now_ns) {
            match self.connect() {
                Ok(stream) => {
                    self.stream = Some(stream);
                    of.set_linked(true);
                }
                Err(why) => self.lost(now_ns, &why.to_string(), of),
            }
        }
        let says: String = of.take_says().into_iter().map(Ask::line).collect();
        let Some(stream) = self.stream.as_mut().filter(|_| !says.is_empty()) else { return };
        // The desktop's own thread waits for nobody: a bundled that takes
        // nothing is as one that is away.
        if let Err(why) = stream.write_all(says.as_bytes()) {
            self.lost(now_ns, &why.to_string(), of);
        }
    }

    fn connect(&self) -> io::Result<UnixStream> {
        let mut stream = connect_now(&self.socket)?;
        stream.write_all(format!("{LINK}\n").as_bytes())?;
        Ok(stream)
    }

    /// The link ended or failed at `now_ns`, which the log says once for as
    /// long as bundled is away.
    fn lost(&mut self, now_ns: u64, why: &str, of: &mut Permissions) {
        if self.retry_in == RETRY_NS {
            log::say(&format!("permissions: bundled does not say what apps may: {why}"));
        }
        self.stream = None;
        self.pending = Vec::new();
        self.retry_at = now_ns.saturating_add(self.retry_in);
        self.retry_in = self.retry_in.saturating_mul(2).min(RETRY_MOST_NS);
        of.set_linked(false);
    }

    /// Reads what bundled wrote, at `now_ns`, and has `of` hear it.
    pub fn hear(&mut self, now_ns: u64, of: &mut Permissions) {
        let why = loop {
            let mut read = [0; 4096];
            let Some(stream) = self.stream.as_mut() else { return };
            match stream.read(&mut read) {
                Ok(0) => break "it closed the link".to_owned(),
                Ok(count) => self.pending.extend_from_slice(&read[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return,
                Err(error) => break error.to_string(),
            }
            if let Err(said) = self.take(of) {
                break format!("it said {said:?}");
            }
        };
        self.lost(now_ns, &why, of);
    }

    /// Takes the lines that are whole off what was read.
    ///
    /// # Errors
    ///
    /// The line that is none of the link's.
    fn take(&mut self, of: &mut Permissions) -> Result<(), String> {
        while let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line[..end]);
            of.hear(Told::read(&line).ok_or_else(|| line.to_string())?);
            // bundled answers.
            self.retry_in = RETRY_NS;
        }
        if self.pending.len() > LINE_MAX { Err("a line without an end".into()) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;

    use manifest::bundle::permissions::at_use::Kind;
    use smithay::reexports::wayland_server::Display;

    use super::*;
    use crate::shell::Shell;

    /// A bundled at a socket of its own, and the link to it.
    fn with_bundled(name: &str) -> (PathBuf, UnixListener, Link, Permissions) {
        let name = format!("permissions-{}-{name}", std::process::id());
        let socket = std::env::temp_dir().join(name);
        // One that a test of before left is in the way.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let display = Display::<Shell>::new().unwrap();
        let link = Link::at(socket.clone());
        (socket, listener, link, Permissions::new(&display.handle()))
    }

    #[test]
    fn bundled_is_told_what_the_link_is_first_and_then_what_there_is_to_say() {
        let (socket, listener, mut link, mut permissions) = with_bundled("first");
        permissions.set_session(false, true);
        link.tick(0, &mut permissions);
        permissions.set_session(true, true);
        link.tick(1, &mut permissions);
        let mut bundled = BufReader::new(listener.accept().unwrap().0);
        for expected in [format!("{LINK}\n"), Ask::Locked.line()] {
            let mut line = String::new();
            bundled.read_line(&mut line).unwrap();
            assert_eq!(line, expected);
        }
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn a_link_that_says_another_thing_or_ends_is_made_anew_later_each_time() {
        for (name, says) in [
            ("refused", &b"error\tonly the window server of a screen session\n"[..]),
            ("ends", b""),
            ("long", &[b'x'; LINE_MAX + 1]),
        ] {
            let (socket, listener, mut link, mut permissions) = with_bundled(name);
            link.tick(0, &mut permissions);
            let mut bundled = listener.accept().unwrap().0;
            bundled.write_all(says).unwrap();
            if says.is_empty() {
                drop(bundled);
            }
            link.hear(5, &mut permissions);
            assert_eq!(link.due(), Some(5 + RETRY_NS), "{name}");
            assert!(!permissions.may(0, Kind::ScreenCapture));
            std::fs::remove_file(&socket).unwrap();
            link.tick(5 + RETRY_NS, &mut permissions);
            assert_eq!(link.due(), Some(5 + 3 * RETRY_NS), "{name}");
        }
    }
}
