// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond's end of a screen session's link to its window server
//! (section 7.5 of the design), and the session's display holder, which
//! sessiond lends the front to.
//!
//! The lines are [`display::screen_link`]'s. A line sessiond does not
//! know is dropped with a line in the log; whether a line it knows is in
//! turn is the session table's to say ([`crate::sessions`]).
//!
//! The picture under a prompt comes in a memory file of sessiond's own,
//! lent to the window server with `picture`, and read back with read(2)
//! once the window server says it drew it: a file a window server chose
//! could be one whose reads wait without end, or that shrinks under a
//! mapping, and sessiond must never stop for a session.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt;

use display::screen_link::{PICTURE_SIDE_MOST, Said, Says};
use launchers::run::Command;
use screen_loan::LineLink;
use sysapi::memory::MemoryFile;

use crate::sessions::Number;

/// The most commands kept that came with `run` lines sessiond has not read
/// yet: as many as a window server has started at a time.
const COMMANDS_MOST: usize = 16;

/// A session's link and holder.
#[derive(Debug)]
pub struct Link {
    line: LineLink,
    /// sessiond's description of the session's holder, which it lends
    /// the front to; the window servers hold their own of the same.
    holder: OwnedFd,
    /// The memory file lent for the picture under a prompt, made at the
    /// first and kept for the next, and the size last asked for.
    picture: Option<(File, (u32, u32))>,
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
        let line = line.keeping_fds(COMMANDS_MOST);
        Ok(Link { line, holder, picture: None })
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

    /// Says `said` to the window server with `fds`, if the link takes it
    /// now. Returns whether it was said.
    pub fn say_with(&mut self, said: &Said, fds: &[BorrowedFd<'_>]) -> bool {
        self.line.say_with(&said.line(), fds)
    }

    /// Asks the window server for a picture of its first screen, of
    /// `size`, in the memory file lent with the line. Returns whether it
    /// was asked.
    pub fn ask_picture(&mut self, size: (u32, u32)) -> bool {
        let (width, height) = size;
        let bytes = u64::from(width) * u64::from(height) * 4;
        if !(1..=PICTURE_SIDE_MOST).contains(&width) || !(1..=PICTURE_SIDE_MOST).contains(&height) {
            return false;
        }
        if self.picture.is_none() {
            match MemoryFile::new().and_then(MemoryFile::into_fd) {
                Ok(fd) => self.picture = Some((File::from(fd), size)),
                Err(err) => {
                    eprintln!("sessiond: no memory file for a picture under a prompt: {err}");
                    return false;
                }
            }
        }
        let Some((file, asked)) = self.picture.as_mut() else { return false };
        // Its old bytes go: a window server that draws nothing leaves
        // black, never a picture of before.
        if let Err(err) = file.set_len(0).and_then(|()| file.set_len(bytes)) {
            eprintln!("sessiond: cannot size the memory file of a picture: {err}");
            return false;
        }
        *asked = size;
        let line = Said::Picture { width, height }.line();
        self.line.say_with(&line, &[file.as_fd()])
    }

    /// The picture the window server drew in the lent memory file, and
    /// its size; none when it made the file too small to hold it.
    pub fn picture(&self) -> Option<(Vec<u8>, (u32, u32))> {
        let (file, size) = self.picture.as_ref()?;
        let mut pixels = vec![0; size.0 as usize * size.1 as usize * 4];
        file.read_exact_at(&mut pixels, 0).ok()?;
        Some((pixels, *size))
    }

    /// The command that came with a `run` line, the oldest not taken yet.
    ///
    /// # Errors
    ///
    /// When none came, or it is no sealed file that holds one, in words for
    /// the person.
    pub fn take_command(&mut self) -> Result<Command, &'static str> {
        Command::unseal(self.line.take_fd().ok_or("The command could not be read.")?)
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
    use crate::testing::soon;

    #[test]
    fn lines_known_are_heard_and_the_others_dropped() {
        let (ours, mut windowd) = UnixStream::pair().unwrap();
        let (holder, _) = UnixStream::pair().unwrap();
        let mut link = Link::new(40, OwnedFd::from(ours), OwnedFd::from(holder)).unwrap();
        windowd.write_all(b"up\nrm -rf /\nlock\nconsole 2\n").unwrap();
        assert_eq!(link.hear(40), [Says::Up { terminal: false }, Says::Lock, Says::Console(2)]);
        link.say(&Said::GiveBack(Why::Lock));
        let mut got = [0u8; 64];
        let read = windowd.read(&mut got).unwrap();
        assert_eq!(&got[..read], b"give-back lock\n");
        drop(windowd);
        assert!(soon(|| {
            assert_eq!(link.hear(40), []);
            link.is_gone()
        }));
    }

    #[test]
    fn a_command_comes_with_its_line_and_only_in_a_sealed_file() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (holder, _) = UnixStream::pair().unwrap();
        let mut link = Link::new(40, OwnedFd::from(ours), OwnedFd::from(holder)).unwrap();
        let mut windowd =
            LineLink::new("desktop", "sessiond".into(), OwnedFd::from(theirs)).unwrap();
        let says =
            |serial| Says::Run { serial, terminal: false, administrator: false, launcher: None };
        let words = vec!["./back up.sh".to_owned(), "a b".to_owned()];
        let command = Command { folder: "/users/ana".into(), words };
        let sealed = command.seal().unwrap();
        // One a window server could still change is not read.
        let open = MemoryFile::new().and_then(MemoryFile::into_fd).unwrap();
        for (serial, file) in [(1, &sealed), (2, &open)] {
            assert!(windowd.say_with(&says(serial).line(), &[file.as_fd()]));
        }
        assert_eq!(link.hear(40), [says(1), says(2)]);
        assert_eq!(link.take_command(), Ok(command));
        assert!(link.take_command().is_err() && link.take_command().is_err());
    }

    #[test]
    fn a_picture_is_drawn_in_a_file_of_sessiond_and_read_back() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (holder, _) = UnixStream::pair().unwrap();
        let mut link = Link::new(40, OwnedFd::from(ours), OwnedFd::from(holder)).unwrap();
        let mut windowd = LineLink::new("desktop", "sessiond".into(), OwnedFd::from(theirs))
            .unwrap()
            .keeping_fds(1);
        assert!(!link.ask_picture((641, 10)));
        assert!(!link.ask_picture((0, 10)));
        assert!(link.ask_picture((2, 1)));
        assert_eq!(windowd.hear(), ["picture 2 1"]);
        let file = File::from(windowd.take_fd().unwrap());
        // Nothing drawn yet: black.
        assert_eq!(link.picture(), Some((vec![0; 8], (2, 1))));
        file.write_all_at(&[1, 2, 3, 255, 4, 5, 6, 255], 0).unwrap();
        assert_eq!(link.picture(), Some((vec![1, 2, 3, 255, 4, 5, 6, 255], (2, 1))));
        // The next is asked in the same file, emptied first.
        assert!(link.ask_picture((1, 1)));
        assert_eq!(windowd.hear(), ["picture 1 1"]);
        assert_eq!(link.picture(), Some((vec![0; 4], (1, 1))));
        // A window server that shrinks the file gives no picture.
        file.set_len(2).unwrap();
        assert_eq!(link.picture(), None);
    }
}
