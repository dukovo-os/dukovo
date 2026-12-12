// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The link between a screen session's window server and sessiond: one
//! line a message, ended by a newline (ADR 1120).
//!
//! The link is a connected Unix stream socket that authd made and
//! handed to the session's keeper, which hands it on to each window
//! server. sessiond draws the sign-in and lock screens and lends the
//! window server the front. It says `front` when it lends it, and asks
//! for it back with `give-back WHY`, which the window server answers by
//! returning the front at once. It also says `locked`, `unlocked` and
//! `console-done`, which this server hears and acts on none of yet. A
//! line it does not know is passed over, so that a later sessiond may
//! say more than this window server hears.
//!
//! The window server says `up` once it serves, `settings` when what
//! the person set of locking is known or changes, and `lock` and
//! `console N` when the person asks for one. No line is longer than
//! [`LINE_MAX`] bytes with its newline: a longer one that arrives is
//! dropped whole, and one is never sent.
//!
//! When the link hangs up, sessiond is gone. The window server goes on
//! and says nothing more. Where a line is lost, look for `desktop:` in
//! the window server's log.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use crate::settings::Locking;

/// The longest line, with its newline.
pub const LINE_MAX: usize = 512;

/// How many bytes of lines may wait to be written. Of more, a line is
/// dropped: sessiond reads no faster than that for good reason only
/// when it is hung.
const WAITING_MOST: usize = 8 * LINE_MAX;

/// Why sessiond asks for the front back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The screen is to lock.
    Lock,
    /// Another person's session is to show.
    Switch,
    /// sessiond has a prompt to show.
    Prompt,
    /// A text console is to show.
    Console,
    /// The power menu is to show.
    Power,
}

impl Why {
    fn parse(word: &str) -> Option<Why> {
        match word {
            "lock" => Some(Why::Lock),
            "switch" => Some(Why::Switch),
            "prompt" => Some(Why::Prompt),
            "console" => Some(Why::Console),
            "power" => Some(Why::Power),
            _ => None,
        }
    }
}

/// A line sessiond says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// The window server is lent the front.
    Front,
    /// The front is to be returned.
    GiveBack(Why),
    /// The session is locked.
    Locked,
    /// The session is unlocked.
    Unlocked,
    /// The text console was shown and left.
    ConsoleDone,
}

impl Said {
    /// What `line`, which has no newline, says; nothing for a line this
    /// window server does not know.
    pub fn parse(line: &str) -> Option<Said> {
        match line.split_once(' ') {
            None => match line {
                "front" => Some(Said::Front),
                "locked" => Some(Said::Locked),
                "unlocked" => Some(Said::Unlocked),
                "console-done" => Some(Said::ConsoleDone),
                _ => None,
            },
            Some(("give-back", why)) => Why::parse(why).map(Said::GiveBack),
            Some(_) => None,
        }
    }
}

/// A line the window server says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    /// The server serves.
    Up,
    /// What the person set of locking.
    Settings(Locking),
    /// The person asked for the screen to lock.
    Lock,
    /// The person asked for the text console of this number.
    Console(u32),
}

impl Says {
    /// The line, with its newline.
    pub fn line(self) -> String {
        match self {
            Says::Up => "up\n".to_owned(),
            Says::Settings(Locking { lock_after, lock_on_lid }) => {
                let lid = if lock_on_lid { "yes" } else { "no" };
                format!("settings lock_after={lock_after} lock_on_lid={lid}\n")
            }
            Says::Lock => "lock\n".to_owned(),
            Says::Console(console) => format!("console {console}\n"),
        }
    }
}

/// Bytes read from the link, cut into lines.
#[derive(Debug, Default)]
struct Lines {
    /// The start of a line whose end has not come.
    part: Vec<u8>,
    /// Whether the line that is coming is too long, and is dropped to
    /// its end.
    dropping: bool,
}

impl Lines {
    /// Takes `bytes` and returns the whole lines in them, without
    /// their newlines. A line that is too long, or is not text, is not
    /// among them.
    fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut whole = Vec::new();
        for piece in bytes.split_inclusive(|&byte| byte == b'\n') {
            let ends = piece.last() == Some(&b'\n');
            if !self.dropping {
                self.part.extend_from_slice(piece);
                if self.part.len() > LINE_MAX {
                    self.dropping = true;
                }
            }
            if !ends {
                if self.dropping {
                    self.part.clear();
                }
                continue;
            }
            let line = std::mem::take(&mut self.part);
            if !std::mem::take(&mut self.dropping)
                && let Ok(text) = str::from_utf8(&line[..line.len() - 1])
            {
                whole.push(text.to_owned());
            }
        }
        whole
    }
}

/// The window server's end of the link.
#[derive(Debug)]
pub struct ScreenLink {
    stream: Option<UnixStream>,
    lines: Lines,
    /// Lines that wait for the link to take them.
    out: Vec<u8>,
}

impl ScreenLink {
    /// The link whose end is `end`, which is read and written without
    /// waiting.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(end: OwnedFd) -> io::Result<ScreenLink> {
        let stream = UnixStream::from(end);
        stream.set_nonblocking(true)?;
        Ok(ScreenLink { stream: Some(stream), lines: Lines::default(), out: Vec::new() })
    }

    /// The link, to wait on, until sessiond has hung up.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// Whether lines wait to be written, so that the link is to be
    /// waited on until it takes more.
    pub fn writes(&self) -> bool {
        self.stream.is_some() && !self.out.is_empty()
    }

    /// Says `says` to sessiond, as far as the link takes it now.
    pub fn say(&mut self, says: Says) {
        let line = says.line();
        if self.stream.is_none() {
            return;
        }
        if self.out.len() + line.len() > WAITING_MOST {
            eprintln!("desktop: sessiond does not read the link; `{}` is dropped", line.trim_end());
            return;
        }
        self.out.extend_from_slice(line.as_bytes());
        self.write();
    }

    /// Writes as much of what waits as the link takes now. A link that
    /// cannot be written to is gone.
    pub fn write(&mut self) {
        let Some(mut stream) = self.stream.as_ref() else { return };
        while !self.out.is_empty() {
            match stream.write(&self.out) {
                Ok(0) => return self.hung_up(),
                Ok(wrote) => {
                    self.out.drain(..wrote);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => return,
                Err(_) => return self.hung_up(),
            }
        }
    }

    /// Reads what sessiond wrote and returns the lines it knows. A line
    /// it does not know is passed over.
    pub fn hear(&mut self) -> Vec<Said> {
        let mut heard = Vec::new();
        let mut bytes = [0u8; 4 * LINE_MAX];
        while let Some(mut stream) = self.stream.as_ref() {
            match stream.read(&mut bytes) {
                Ok(0) => self.hung_up(),
                Ok(read) => {
                    let said = self.lines.push(&bytes[..read]).into_iter();
                    heard.extend(said.filter_map(|line| Said::parse(&line)));
                    continue;
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(_) => self.hung_up(),
            }
            break;
        }
        heard
    }

    /// sessiond is gone: nothing more is read or written.
    fn hung_up(&mut self) {
        if self.stream.take().is_some() {
            eprintln!("desktop: sessiond hung up the link");
        }
        self.out.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn pair() -> (ScreenLink, UnixStream) {
        let (ours, sessiond) = UnixStream::pair().unwrap();
        (ScreenLink::new(OwnedFd::from(ours)).unwrap(), sessiond)
    }

    #[test]
    fn the_lines_sessiond_says_are_parsed_and_the_others_passed_over() {
        let said = Said::parse;
        assert_eq!(said("front"), Some(Said::Front));
        assert_eq!(said("locked"), Some(Said::Locked));
        assert_eq!(said("unlocked"), Some(Said::Unlocked));
        assert_eq!(said("console-done"), Some(Said::ConsoleDone));
        for (word, why) in [
            ("lock", Why::Lock),
            ("switch", Why::Switch),
            ("prompt", Why::Prompt),
            ("console", Why::Console),
            ("power", Why::Power),
        ] {
            assert_eq!(Said::parse(&format!("give-back {word}")), Some(Said::GiveBack(why)));
        }
        // Later work adds lines, and a reason this one lacks.
        for unknown in [
            "",
            "lid closed",
            "brightness 40",
            "give-back",
            "give-back soon",
            "give-back lock now",
            "front now",
            "Front",
            " front",
            "sign-out forced",
        ] {
            assert_eq!(said(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn the_lines_the_window_server_says_are_formatted() {
        assert_eq!(Says::Up.line(), "up\n");
        assert_eq!(Says::Lock.line(), "lock\n");
        assert_eq!(Says::Console(3).line(), "console 3\n");
        let locking = |lock_after, lock_on_lid| Says::Settings(Locking { lock_after, lock_on_lid });
        assert_eq!(locking(300, true).line(), "settings lock_after=300 lock_on_lid=yes\n");
        assert_eq!(locking(0, false).line(), "settings lock_after=0 lock_on_lid=no\n");
        assert_eq!(locking(86400, true).line(), "settings lock_after=86400 lock_on_lid=yes\n");
        for says in [Says::Up, Says::Lock, Says::Console(6), locking(86400, false)] {
            assert!(says.line().len() <= LINE_MAX);
        }
    }

    #[test]
    fn lines_are_cut_where_they_end_however_the_bytes_come() {
        let mut lines = Lines::default();
        assert_eq!(lines.push(b"fro"), Vec::<String>::new());
        assert_eq!(lines.push(b"nt\nlocked\nunl"), ["front", "locked"]);
        assert_eq!(lines.push(b"ocked\n\n"), ["unlocked", ""]);
        // A line that is not text is dropped, and the next is heard.
        assert_eq!(lines.push(b"\xff\xfe\nfront\n"), ["front"]);
    }

    #[test]
    fn a_line_that_is_too_long_is_dropped_whole_and_the_next_is_heard() {
        let mut lines = Lines::default();
        let long = "x".repeat(LINE_MAX);
        // LINE_MAX bytes with the newline are the most.
        let longest = format!("{}\n", "y".repeat(LINE_MAX - 1));
        assert_eq!(lines.push(longest.as_bytes()).len(), 1);
        assert_eq!(lines.push(format!("{long}\nfront\n").as_bytes()), ["front"]);
        // One that comes in pieces, with no end for a long while.
        assert_eq!(lines.push(&[b'z'; 2 * LINE_MAX]), Vec::<String>::new());
        assert_eq!(lines.push(&[b'z'; 2 * LINE_MAX]), Vec::<String>::new());
        assert!(lines.part.is_empty());
        assert_eq!(lines.push(b"zz\nlocked\n"), ["locked"]);
    }

    #[test]
    fn what_sessiond_says_is_heard_as_it_comes_and_the_unknown_passed_over() {
        let (mut link, mut sessiond) = pair();
        assert_eq!(link.hear(), []);
        sessiond.write_all(b"front\nlocked\nlid closed\nbrightness 4").unwrap();
        assert_eq!(link.hear(), [Said::Front, Said::Locked]);
        sessiond.write_all(b"0\ngive-back console\nconsole-done\n").unwrap();
        assert_eq!(link.hear(), [Said::GiveBack(Why::Console), Said::ConsoleDone]);
        sessiond.write_all(b"unlocked\n").unwrap();
        assert_eq!(link.hear(), [Said::Unlocked]);
    }

    #[test]
    fn the_window_server_s_lines_reach_sessiond_in_order() {
        let (mut link, mut sessiond) = pair();
        link.say(Says::Up);
        link.say(Says::Settings(Locking { lock_after: 60, lock_on_lid: false }));
        link.say(Says::Console(2));
        link.say(Says::Lock);
        let mut got = [0u8; 256];
        let read = sessiond.read(&mut got).unwrap();
        let expected = "up\nsettings lock_after=60 lock_on_lid=no\nconsole 2\nlock\n";
        assert_eq!(&got[..read], expected.as_bytes());
        assert!(!link.writes());
    }

    #[test]
    fn a_link_sessiond_hung_up_says_and_hears_nothing_more() {
        let (mut link, sessiond) = pair();
        drop(sessiond);
        assert_eq!(link.hear(), []);
        assert!(link.waited_on().is_none());
        link.say(Says::Up);
        assert!(!link.writes());
    }

    #[test]
    fn lines_that_a_stuck_sessiond_does_not_read_are_dropped_past_a_limit() {
        let (mut link, _sessiond) = pair();
        for _ in 0..100_000 {
            link.say(Says::Settings(Locking { lock_after: 1, lock_on_lid: true }));
        }
        assert!(link.out.len() <= WAITING_MOST);
        assert!(link.writes());
    }
}
