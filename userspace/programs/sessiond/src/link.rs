// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond's end of a screen session's link to its window server
//! (section 7.5 of the design), and the session's display holder, which
//! sessiond lends the front to.
//!
//! The lines are [`display::screen_link`]'s. A line sessiond does not
//! know is dropped with a line in the log; whether a line it knows is in
//! turn is the session table's to say ([`crate::sessions`]).

use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};

use display::screen_link::{Said, Says};
use screen_loan::LineLink;

use crate::sessions::Number;

/// A session's link and holder.
#[derive(Debug)]
pub struct Link {
    line: LineLink,
    /// sessiond's description of the session's holder, which it lends
    /// the front to; the window servers hold their own of the same.
    holder: OwnedFd,
}

impl Link {
    /// The link of session `number` whose end is `end`, with its
    /// `holder`.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(number: Number, end: OwnedFd, holder: OwnedFd) -> io::Result<Link> {
        let line = LineLink::new("sessiond", format!("session {number}"), end)?;
        Ok(Link { line, holder })
    }

    /// The session's holder.
    pub fn holder(&self) -> BorrowedFd<'_> {
        use std::os::fd::AsFd;
        self.holder.as_fd()
    }

    /// The link, to wait on, until the window server's end hangs up.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.line.waited_on()
    }

    /// Whether lines wait to be written.
    pub fn writes(&self) -> bool {
        self.line.writes()
    }

    /// Writes what waits, as far as the link takes it now.
    pub fn write(&mut self) {
        self.line.write();
    }

    /// Whether the window server's end hung up: its keeper ended.
    pub fn is_gone(&self) -> bool {
        self.line.is_gone()
    }

    /// Says `said` to the window server.
    pub fn say(&mut self, said: &Said) {
        self.line.say(&said.line());
    }

    /// What the window server said that sessiond knows. The rest is
    /// dropped, with a line in the log.
    pub fn hear(&mut self, number: Number) -> Vec<Says> {
        let mut heard = Vec::new();
        for line in self.line.hear() {
            match Says::parse(&line) {
                Some(says) => heard.push(says),
                None => {
                    let shown: String = line
                        .chars()
                        .take(64)
                        .map(|c| if c.is_control() { '?' } else { c })
                        .collect();
                    eprintln!(
                        "sessiond: session {number} said `{shown}`, which is not a line of the link"
                    );
                }
            }
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use display::screen_link::Why;

    use super::*;

    #[test]
    fn lines_known_are_heard_and_the_others_dropped() {
        let (ours, mut windowd) = UnixStream::pair().unwrap();
        let (holder, _) = UnixStream::pair().unwrap();
        let mut link = Link::new(40, OwnedFd::from(ours), OwnedFd::from(holder)).unwrap();
        windowd.write_all(b"up\nrm -rf /\nlock\nconsole 2\n").unwrap();
        assert_eq!(link.hear(40), [Says::Up, Says::Lock, Says::Console(2)]);
        link.say(&Said::GiveBack(Why::Lock));
        let mut got = [0u8; 64];
        let read = windowd.read(&mut got).unwrap();
        assert_eq!(&got[..read], b"give-back lock\n");
        drop(windowd);
        assert_eq!(link.hear(40), []);
        assert!(link.is_gone());
    }
}
