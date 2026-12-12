// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Either end of the link between sessiond(8) and a screen session's
//! window server: lines read and written without waiting, as
//! [`display::screen_link`] cuts and spells them.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use display::screen_link::{LINE_MAX, Lines};

/// How many bytes of lines may wait to be written. Of more, a line is
/// dropped: the other end reads no slower than that unless it is hung.
pub const WAITING_MOST: usize = 8 * LINE_MAX;

/// How many reads one hearing makes at most, so that an end that writes
/// without end cannot keep the other's loop from the rest of its work.
const READS_MOST: usize = 16;

/// One end of a link.
#[derive(Debug)]
pub struct LineLink {
    /// Who this end is, for the log: `desktop`, `sessiond`.
    who: &'static str,
    /// The other end, for the log: `sessiond`, `session 4021`.
    other: String,
    stream: Option<UnixStream>,
    lines: Lines,
    /// Lines that wait for the link to take them.
    out: Vec<u8>,
}

impl LineLink {
    /// The link whose end is `end`, which is read and written without
    /// waiting.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(who: &'static str, other: String, end: OwnedFd) -> io::Result<LineLink> {
        let stream = UnixStream::from(end);
        stream.set_nonblocking(true)?;
        Ok(LineLink { who, other, stream: Some(stream), lines: Lines::default(), out: Vec::new() })
    }

    /// The link, to wait on, until the other end has hung up.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// Whether the other end hung up.
    pub fn is_gone(&self) -> bool {
        self.stream.is_none()
    }

    /// Whether lines wait to be written, so that the link is to be
    /// waited on until it takes more.
    pub fn writes(&self) -> bool {
        self.stream.is_some() && !self.out.is_empty()
    }

    /// Says `line`, with its newline, as far as the link takes it now.
    /// A line longer than [`LINE_MAX`] is never sent.
    pub fn say(&mut self, line: &str) {
        if self.stream.is_none() {
            return;
        }
        let shown = line.trim_end();
        if line.len() > LINE_MAX || !line.ends_with('\n') || shown.contains('\n') {
            eprintln!("{}: `{shown}` is not one line for {}: not said", self.who, self.other);
            return;
        }
        if self.out.len() + line.len() > WAITING_MOST {
            eprintln!("{}: {} does not read the link; `{shown}` is dropped", self.who, self.other);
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

    /// Reads what the other end wrote and returns its whole lines,
    /// without their newlines.
    pub fn hear(&mut self) -> Vec<String> {
        let mut heard = Vec::new();
        let mut bytes = [0u8; 4 * LINE_MAX];
        for _ in 0..READS_MOST {
            let Some(mut stream) = self.stream.as_ref() else { break };
            match stream.read(&mut bytes) {
                Ok(0) => self.hung_up(),
                Ok(read) => {
                    heard.extend(self.lines.push(&bytes[..read]));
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

    /// The other end is gone: nothing more is read or written.
    fn hung_up(&mut self) {
        if self.stream.take().is_some() {
            eprintln!("{}: {} hung up the link", self.who, self.other);
        }
        self.out.clear();
        self.lines.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (LineLink, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (LineLink::new("desktop", "sessiond".into(), OwnedFd::from(ours)).unwrap(), theirs)
    }

    #[test]
    fn lines_are_heard_as_they_come() {
        let (mut link, mut other) = pair();
        assert_eq!(link.hear(), Vec::<String>::new());
        other.write_all(b"front\nlocked\nlid clo").unwrap();
        assert_eq!(link.hear(), ["front", "locked"]);
        other.write_all(b"sed\n").unwrap();
        assert_eq!(link.hear(), ["lid closed"]);
    }

    #[test]
    fn lines_said_reach_the_other_end_in_order() {
        let (mut link, mut other) = pair();
        link.say("up\n");
        link.say("console 2\n");
        let mut got = [0u8; 64];
        let read = other.read(&mut got).unwrap();
        assert_eq!(&got[..read], b"up\nconsole 2\n");
        assert!(!link.writes());
    }

    #[test]
    fn what_is_not_one_line_is_never_said() {
        let (mut link, mut other) = pair();
        link.say("two\nlines\n");
        link.say("no end");
        link.say(&format!("{}\n", "x".repeat(LINE_MAX)));
        link.say("up\n");
        let mut got = [0u8; 2 * LINE_MAX];
        let read = other.read(&mut got).unwrap();
        assert_eq!(&got[..read], b"up\n");
    }

    #[test]
    fn a_link_hung_up_says_and_hears_nothing_more() {
        let (mut link, other) = pair();
        drop(other);
        assert_eq!(link.hear(), Vec::<String>::new());
        assert!(link.is_gone());
        assert!(link.waited_on().is_none());
        link.say("up\n");
        assert!(!link.writes());
    }

    #[test]
    fn lines_an_end_that_is_stuck_does_not_read_are_dropped_past_a_limit() {
        let (mut link, _other) = pair();
        for _ in 0..100_000 {
            link.say("settings lock_after=1 lock_on_lid=yes\n");
        }
        assert!(link.out.len() <= WAITING_MOST);
        assert!(link.writes());
    }
}
