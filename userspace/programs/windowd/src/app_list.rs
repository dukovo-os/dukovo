// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd's connection to bundled(8), which says which launchers the
//! person's bundles have, now and each time that changes (launchers(5),
//! ADR 1203). The desktop tells by them whose a window is
//! ([`crate::shell_protocol::belongs`]) and what may be started.
//!
//! The list is followed only in a desktop that has desktopd. While bundled
//! is away the last list holds, and it is tried again with longer and
//! longer waits. When apps are missing, `log desktop windowd` shows why the
//! connection was lost, and bundled's own log why it passed over a bundle.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use launchers::Launcher;
use sysapi::net::connect_now;

use crate::log;

/// Where bundled answers.
const SOCKET: &str = "/system/live/bundled/socket";

/// The most bytes of a list: more than the most launchers a list holds
/// have with their longest names, keywords and tasks.
const LIST_MOST: usize = 4 * 1024 * 1024;

/// The line that ends a list.
const END: &[u8] = b"end\n";

/// How long after a connection that gave no list the next is made, and how
/// long at the most after several.
const RETRY_NS: u64 = 1_000_000_000;
const RETRY_MOST_NS: u64 = 60_000_000_000;

/// The connection to bundled.
#[derive(Debug)]
pub struct AppList {
    socket: PathBuf,
    /// The number of the desktop's person.
    own: u32,
    stream: Option<UnixStream>,
    /// What was read of the next list.
    pending: Vec<u8>,
    /// When bundled is tried next, on the monotonic clock, while there is
    /// no connection.
    retry_at: u64,
    /// How long after a try that fails the next one is.
    retry_in: u64,
}

impl AppList {
    /// No connection yet, for the desktop of the person of number `own`:
    /// the first try is due at once.
    pub fn new(own: u32) -> AppList {
        AppList::at(SOCKET.into(), own)
    }

    /// As [`AppList::new`], with bundled's socket at `socket`.
    fn at(socket: PathBuf, own: u32) -> AppList {
        AppList { socket, own, stream: None, pending: Vec::new(), retry_at: 0, retry_in: RETRY_NS }
    }

    /// The descriptor to wait on until it can be read, while there is a
    /// connection.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// When bundled is tried next, on the monotonic clock, while there is
    /// no connection.
    pub fn due(&self) -> Option<u64> {
        self.stream.is_none().then_some(self.retry_at)
    }

    /// Connects to bundled at `now_ns`, if that is due.
    pub fn tick(&mut self, now_ns: u64) {
        if self.due().is_some_and(|due| due <= now_ns) {
            match self.connect() {
                Ok(stream) => self.stream = Some(stream),
                Err(why) => self.lost(now_ns, &why.to_string()),
            }
        }
    }

    fn connect(&self) -> io::Result<UnixStream> {
        // The desktop's own thread waits for nobody: one that is too busy to
        // take the connection is tried again.
        let mut stream = connect_now(&self.socket)?;
        // A new connection has room for the one line.
        stream.write_all(launchers::request(self.own, true).as_bytes())?;
        Ok(stream)
    }

    /// The connection ended or failed at `now_ns`, which the log says once
    /// for as long as bundled is away.
    fn lost(&mut self, now_ns: u64, why: &str) {
        if self.retry_in == RETRY_NS {
            log::say(&format!("the list of the apps does not come from bundled: {why}"));
        }
        self.stream = None;
        self.pending = Vec::new();
        self.retry_at = now_ns.saturating_add(self.retry_in);
        self.retry_in = self.retry_in.saturating_mul(2).min(RETRY_MOST_NS);
    }

    /// Reads what bundled wrote, at `now_ns`. Returns the last list that
    /// came whole, if one did.
    pub fn hear(&mut self, now_ns: u64) -> Option<Vec<Launcher>> {
        let mut came = None;
        let why = loop {
            let mut read = [0; 16 * 1024];
            let stream = self.stream.as_mut()?;
            match stream.read(&mut read) {
                Ok(0) => break "it closed the connection".to_owned(),
                Ok(count) => self.pending.extend_from_slice(&read[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return came,
                Err(error) => break error.to_string(),
            }
            match self.take() {
                Ok(list) => came = list.or(came),
                Err(why) => break why.to_string(),
            }
        };
        self.lost(now_ns, &why);
        came
    }

    /// Takes the lists that are whole off what was read, and gives the last
    /// of them.
    fn take(&mut self) -> io::Result<Option<Vec<Launcher>>> {
        // A keyword may be the same word, and is no line of its own.
        let pending = &self.pending;
        let ends =
            |at: usize| pending[at..].starts_with(END) && (at == 0 || pending[at - 1] == b'\n');
        let last = (0..pending.len()).rev().find(|at| ends(*at));
        let Some(whole) = last.map(|at| at + END.len()) else {
            if self.pending.len() > LIST_MOST || self.pending.starts_with(b"error ") {
                return Err(self.refusal());
            }
            return Ok(None);
        };
        let rest = self.pending.split_off(whole);
        let whole = core::mem::replace(&mut self.pending, rest);
        let (mut lists, mut came) = (&*whole, None);
        while let Some(list) = launchers::read(&mut lists)? {
            came = Some(list);
        }
        // bundled answers.
        self.retry_in = RETRY_NS;
        Ok(came)
    }

    /// Why what was read is no list.
    fn refusal(&self) -> io::Error {
        let said = launchers::read(&mut &*self.pending);
        said.err().unwrap_or_else(|| io::Error::other("the list is too long"))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    /// A launcher of the ID `id`.
    fn launcher(id: &str) -> Launcher {
        Launcher {
            id: id.into(),
            name: "Notes".into(),
            summary: "Write notes".into(),
            keywords: vec!["the".into(), "end".into()],
            icon: "notes.svg".into(),
            terminal: false,
            tasks: Vec::new(),
            listed: true,
            update_waits: false,
            everyones: false,
            publisher: "Example".into(),
            maker: 0,
            version: "1.0.0".into(),
            developed: None,
            added: false,
            adds: false,
            removed: Vec::new(),
        }
    }

    /// A bundled at a socket of its own, and the list that follows it.
    fn with_bundled(name: &str) -> (PathBuf, UnixListener, AppList) {
        let socket = std::env::temp_dir().join(format!("app-list-{}-{name}", std::process::id()));
        // One that a test of before left is in the way.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let list = AppList::at(socket.clone(), 1000);
        (socket, listener, list)
    }

    /// The IDs of the list that came at `now_ns`, if one did.
    fn ids(list: &mut AppList, now_ns: u64) -> Option<Vec<String>> {
        let came = list.hear(now_ns)?;
        Some(came.into_iter().map(|launcher| launcher.id).collect())
    }

    #[test]
    fn a_list_comes_when_it_is_whole_and_again_when_it_changes() {
        let (socket, listener, mut list) = with_bundled("whole");
        assert_eq!((list.due(), list.waited_on().is_some()), (Some(0), false));
        list.tick(5);
        assert_eq!((list.due(), list.waited_on().is_some()), (None, true));
        let mut bundled = listener.accept().unwrap().0;
        let mut asked = [0; 64];
        let count = bundled.read(&mut asked).unwrap();
        assert_eq!(&asked[..count], launchers::request(1000, true).as_bytes());

        let one = launchers::write(&[launcher("org.example.notes/main")]);
        let (first, rest) = one.split_at(one.len() - 2);
        bundled.write_all(first).unwrap();
        assert_eq!(ids(&mut list, 6), None);
        bundled.write_all(rest).unwrap();
        assert_eq!(ids(&mut list, 7), Some(vec!["org.example.notes/main".to_owned()]));
        assert_eq!(ids(&mut list, 8), None);

        // Of two that came at once the last holds, and what follows stays.
        let two = launchers::write(&[launcher("org.example.b/main")]);
        bundled.write_all(&[&*one, &*two, first].concat()).unwrap();
        assert_eq!(ids(&mut list, 9), Some(vec!["org.example.b/main".to_owned()]));
        bundled.write_all(rest).unwrap();
        assert_eq!(ids(&mut list, 10), Some(vec!["org.example.notes/main".to_owned()]));
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn a_bundled_that_is_away_is_tried_again_and_later_each_time() {
        let (socket, listener, mut list) = with_bundled("away");
        list.tick(0);
        drop(listener.accept().unwrap());
        assert_eq!(ids(&mut list, 10), None);
        assert_eq!(list.due(), Some(10 + RETRY_NS));
        list.tick(9 + RETRY_NS);
        assert_eq!(list.due(), Some(10 + RETRY_NS), "it is not tried before");
        std::fs::remove_file(&socket).unwrap();
        list.tick(10 + RETRY_NS);
        assert_eq!(list.due(), Some(10 + 3 * RETRY_NS));
        for _ in 0..10 {
            list.tick(list.due().unwrap());
        }
        assert_eq!(list.retry_in, RETRY_MOST_NS);

        // One that answers again is tried at once when it is lost next.
        let listener = UnixListener::bind(&socket).unwrap();
        list.tick(list.due().unwrap());
        let mut bundled = listener.accept().unwrap().0;
        bundled.write_all(&launchers::write(&[])).unwrap();
        drop(bundled);
        assert_eq!(ids(&mut list, 77), Some(Vec::new()));
        assert_eq!(list.due(), Some(77 + RETRY_NS));
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn what_is_no_list_ends_the_connection() {
        for (name, said) in [
            ("error", &b"error another person's launchers are theirs\n"[..]),
            ("line", b"launcher\tonly this\nend\n"),
            ("word", b"nothing of a list\nend\n"),
        ] {
            let (socket, listener, mut list) = with_bundled(name);
            list.tick(0);
            let mut bundled = listener.accept().unwrap().0;
            bundled.write_all(said).unwrap();
            assert_eq!(ids(&mut list, 5), None, "{name}");
            assert_eq!(list.due(), Some(5 + RETRY_NS), "{name}");
            std::fs::remove_file(socket).unwrap();
        }
    }
}
