// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens, borrowed from consoled (consoled(8), ADR 0713).
//!
//! consoled has the screens and lends them to the desktop, which then
//! stands in the console that showed. windowd keeps the connection it
//! asked on: through it consoled knows the desktop still wants its
//! console, and windowd says which console is to show when it gives the
//! screens back for one. When the person chooses the desktop's console
//! again, consoled lends the screens again and the display layer says
//! EVENT_FRONT.
//!
//! On the same connection consoled says what is asked for on the
//! desktop's console: a password, an answer, or nothing any more (ADR
//! 0846). windowd never reads one: it shows that one waits, and the
//! person presses the secure key to give it at consoled's own prompt.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use display::loan::{self, Answer, Ask, LINE_MAX, SOCKET, Told};
use sysapi::net;

/// The most reads of consoled's connection in one turn of the loop. It
/// writes a line when a prompt comes or goes, so one read has them all,
/// and what a read leaves wakes the next wait.
const READS_MOST: usize = 4;

/// The loan.
#[derive(Debug)]
pub struct Borrowed {
    /// The connection to consoled, until consoled ends.
    consoled: Option<UnixStream>,
    /// The console the desktop stands in.
    console: u32,
    /// What consoled wrote of a line that is not whole yet.
    line: Vec<u8>,
}

impl Borrowed {
    /// Asks consoled for the screens. Returns the loan and the holder
    /// of the screens, which is in front.
    ///
    /// # Errors
    ///
    /// Why the screens were not lent, for the person to read.
    pub fn ask() -> Result<(Borrowed, OwnedFd), String> {
        let consoled = UnixStream::connect(SOCKET).map_err(|err| format!("{SOCKET}: {err}"))?;
        let mut line = [0u8; LINE_MAX];
        let mut passed = Vec::new();
        let read = net::receive_with_fds(&consoled, &mut line, &mut passed, 1)
            .map_err(|err| format!("{SOCKET}: {err}"))?;
        let line = String::from_utf8_lossy(&line[..read]);
        match (Answer::parse(&line), passed.pop()) {
            (Some(Answer::Lent(console)), Some(holder)) => {
                // Its lines from here on are read when they come.
                consoled.set_nonblocking(true).map_err(|err| format!("{SOCKET}: {err}"))?;
                Ok((Borrowed { consoled: Some(consoled), console, line: Vec::new() }, holder))
            }
            (Some(Answer::Busy), _) => {
                Err("another program has the screens, or no screen shows the consoles".to_owned())
            }
            (Some(Answer::Refused), _) => Err("the desktop is started by root, or from the \
                 console that shows on the screens"
                .to_owned()),
            (Some(Answer::Failed), _) => {
                Err("consoled could not lend the screens; its log says why".to_owned())
            }
            _ => Err(format!("consoled answered `{}`", line.trim_end())),
        }
    }

    /// The connection, to wait on: it is readable when consoled wrote a
    /// line or ended.
    pub fn consoled(&self) -> Option<BorrowedFd<'_>> {
        self.consoled.as_ref().map(AsFd::as_fd)
    }

    /// Reads what consoled wrote, and returns what it told.
    ///
    /// When consoled ended, or wrote what is no line of its, the
    /// connection is closed. The desktop keeps the screens, and the
    /// consoled that starts in its place stands under it
    /// (radix-display(2), STAND_UNDER). The prompts of the consoled
    /// that ended are gone with it, so nothing is asked for.
    pub fn hear(&mut self) -> Vec<Told> {
        let Some(consoled) = &self.consoled else { return Vec::new() };
        let mut told = Vec::new();
        let mut bytes = [0u8; 4 * LINE_MAX];
        let mut ended = false;
        for _ in 0..READS_MOST {
            match (&*consoled).read(&mut bytes) {
                Ok(0) => ended = true,
                Ok(read) => match loan::said(&mut self.line, &bytes[..read], Told::parse) {
                    Some(said) => {
                        told.extend(said);
                        continue;
                    }
                    None => ended = true,
                },
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(_) => ended = true,
            }
            break;
        }
        if ended {
            self.consoled = None;
            self.line.clear();
            told.push(Told::Prompt(None));
        }
        told
    }

    /// Whether the desktop is to give the screens back so that
    /// `console` shows, which this tells consoled. Not for the
    /// desktop's own console, and not once consoled ended: the consoled
    /// after it would not lend the screens again.
    ///
    /// # Errors
    ///
    /// What write(2) fails with.
    pub fn leaves_for(&mut self, console: u32) -> io::Result<bool> {
        let Some(consoled) = self.consoled.as_mut().filter(|_| console != self.console) else {
            return Ok(false);
        };
        consoled.write_all(Ask::Console(console).line().as_bytes())?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use display::loan::Asked;

    use super::*;

    const PASSWORD: Told = Told::Prompt(Some(Asked::Password));
    const QUESTION: Told = Told::Prompt(Some(Asked::Question));
    const NOTHING: Told = Told::Prompt(None);

    /// A loan whose consoled is the other end returned.
    fn lent() -> (Borrowed, UnixStream) {
        let (ours, consoled) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (Borrowed { consoled: Some(ours), console: 2, line: Vec::new() }, consoled)
    }

    #[test]
    fn consoled_s_lines_are_heard_as_they_come_and_its_end_asks_for_nothing() {
        let (mut borrowed, mut consoled) = lent();
        assert_eq!(borrowed.hear(), []);
        consoled.write_all(b"prompt password\npro").unwrap();
        assert_eq!(borrowed.hear(), [PASSWORD]);
        consoled.write_all(b"mpt none\nprompt question\n").unwrap();
        assert_eq!(borrowed.hear(), [NOTHING, QUESTION]);
        assert!(borrowed.consoled().is_some());
        // consoled ended with a prompt waiting: the prompt went with it.
        drop(consoled);
        assert_eq!(borrowed.hear(), [NOTHING]);
        assert!(borrowed.consoled().is_none());
        assert_eq!(borrowed.hear(), []);
        assert!(!borrowed.leaves_for(3).unwrap());
    }

    #[test]
    fn a_consoled_that_writes_what_is_no_line_of_its_is_heard_no_more() {
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(b"prompt password\nlent 2\nprompt password\n").unwrap();
        assert_eq!(borrowed.hear(), [NOTHING]);
        assert!(borrowed.consoled().is_none());
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(&[b'p'; LINE_MAX]).unwrap();
        assert_eq!(borrowed.hear(), [NOTHING]);
        assert!(borrowed.consoled().is_none());
    }

    #[test]
    fn the_desktop_says_which_console_it_leaves_for_but_not_its_own() {
        let (mut borrowed, mut consoled) = lent();
        assert!(!borrowed.leaves_for(2).unwrap());
        assert!(borrowed.leaves_for(3).unwrap());
        let mut line = [0u8; LINE_MAX];
        let read = consoled.read(&mut line).unwrap();
        assert_eq!(Ask::parse(str::from_utf8(&line[..read]).unwrap()), Some(Ask::Console(3)));
    }
}
