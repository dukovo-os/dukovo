// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Either end of the link between sessiond(8) and a screen session's
//! window server: lines read and written without waiting, as
//! [`display::screen_link`] cuts and spells them, and a descriptor sent
//! along with a line (SCM_RIGHTS).

use std::io::{self, ErrorKind, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use display::screen_link::{LINE_MAX, Lines};
use sysapi::net;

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
    /// The descriptors that came along the link, oldest first, until
    /// they are taken.
    fds: Vec<OwnedFd>,
    /// How many may wait: those that come beyond are closed.
    fds_most: usize,
}

impl LineLink {
    /// The link whose end is `end`, which is read and written without
    /// waiting. It keeps none of the descriptors that come along it.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(who: &'static str, other: String, end: OwnedFd) -> io::Result<LineLink> {
        let stream = UnixStream::from(end);
        stream.set_nonblocking(true)?;
        Ok(LineLink {
            who,
            other,
            stream: Some(stream),
            lines: Lines::default(),
            out: Vec::new(),
            fds: Vec::new(),
            fds_most: 0,
        })
    }

    /// The link, keeping up to `most` of the descriptors that come
    /// along it until they are taken ([`LineLink::take_fd`]).
    #[must_use]
    pub fn keeping_fds(mut self, most: usize) -> LineLink {
        self.fds_most = most.min(net::FDS_MAX);
        self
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

    /// Says `line`, with its newline, and `fds` along with it: the
    /// descriptors reach the other end with the line's first byte. Only
    /// when no line waits to be written, so that they go with this line
    /// and no other; otherwise, or when the link takes nothing now, the
    /// line is dropped. Returns whether it was said.
    pub fn say_with(&mut self, line: &str, fds: &[BorrowedFd<'_>]) -> bool {
        let shown = line.trim_end();
        if line.len() > LINE_MAX || !line.ends_with('\n') || shown.contains('\n') {
            eprintln!("{}: `{shown}` is not one line for {}: not said", self.who, self.other);
            return false;
        }
        self.write();
        let Some(stream) = self.stream.as_ref() else { return false };
        if !self.out.is_empty() {
            eprintln!("{}: {} does not read the link; `{shown}` is dropped", self.who, self.other);
            return false;
        }
        match net::send_once_with_fds(stream, line.as_bytes(), fds) {
            Ok(sent) => {
                // What the link did not take goes when it has room: the
                // descriptors went with the first byte.
                self.out.extend_from_slice(&line.as_bytes()[sent..]);
                true
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                eprintln!("{}: the link to {} is full; `{shown}` is dropped", self.who, self.other);
                false
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => false,
            Err(_) => {
                self.hung_up();
                false
            }
        }
    }

    /// The oldest descriptor that came along the link and is not yet
    /// taken.
    pub fn take_fd(&mut self) -> Option<OwnedFd> {
        (!self.fds.is_empty()).then(|| self.fds.remove(0))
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
            let Some(stream) = self.stream.as_ref() else { break };
            match net::receive_with_fds(stream, &mut bytes, &mut self.fds, self.fds_most) {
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
        self.fds.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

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
    fn a_descriptor_goes_with_its_line_and_is_kept_only_where_asked() {
        use std::fs::File;
        use std::io::Seek;

        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut sender =
            LineLink::new("sessiond", "session 4".into(), OwnedFd::from(ours)).unwrap();
        let mut keeper = LineLink::new("desktop", "sessiond".into(), OwnedFd::from(theirs))
            .unwrap()
            .keeping_fds(1);
        let mut file = File::from(sysapi::memory::MemoryFile::new().unwrap().into_fd().unwrap());
        file.write_all(b"pixels").unwrap();
        assert!(sender.say_with("picture 2 1\n", &[file.as_fd()]));
        assert!(sender.say_with("picture 2 1\n", &[file.as_fd()]));
        sender.say("front\n");
        assert_eq!(keeper.hear(), ["picture 2 1", "picture 2 1", "front"]);
        // One kept: the second was closed as it came.
        let mut got = File::from(keeper.take_fd().unwrap());
        assert!(keeper.take_fd().is_none());
        got.rewind().unwrap();
        let mut read = String::new();
        got.read_to_string(&mut read).unwrap();
        assert_eq!(read, "pixels");
        // An end that keeps none closes what comes.
        assert!(keeper.say_with("picture 2 1\n", &[file.as_fd()]));
        assert_eq!(sender.hear(), ["picture 2 1"]);
        assert!(sender.take_fd().is_none());
        assert!(!keeper.say_with("two\nlines\n", &[file.as_fd()]));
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
