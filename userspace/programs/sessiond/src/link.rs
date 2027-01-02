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
//! While something reads the screens to the person, the window server has
//! a second connection, for what its screen reader has said and shown in
//! braille ([`Aloud`], ADR 1188), which it is handed over the first. A
//! window server that ends takes that one with it, and the next, which the
//! keeper hands the link on to, is handed another once it serves.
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

use display::loan::Told;
use display::loan::reader::{Readers, Screen};
use display::screen_link::{PICTURE_SIDE_MOST, Said, Says};
use launchers::run::Command;
use screen_loan::aloud::Heard;
use screen_loan::{Aloud, LineLink};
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
    /// Whether a window server serves that was not handed `aloud` yet, or
    /// has it.
    serves: bool,
    /// The connection of its screen reader, while something reads.
    aloud: Option<Aloud>,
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
        Ok(Link { line, holder, picture: None, serves: false, aloud: None })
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

    /// A window server serves from now on, maybe another than before: it is
    /// handed a connection for its screen reader of its own.
    pub fn served(&mut self) {
        (self.serves, self.aloud) = (true, None);
    }

    /// Has the window server know that `readers` read the screens: it is
    /// handed a connection for its screen reader when something does, and
    /// hung up on when nothing does any more.
    pub fn read_by(&mut self, readers: Readers) {
        if !readers.any() {
            self.aloud = None;
            return;
        }
        // The line goes with its descriptor once nothing waits before it.
        if self.aloud.is_none() && self.serves && !self.line.writes() {
            match Aloud::pair() {
                Ok((aloud, theirs)) => {
                    if self.say_with(&Said::Reader, &[theirs.as_fd()]) {
                        self.aloud = Some(aloud);
                    }
                }
                Err(err) => {
                    eprintln!("sessiond: no connection for a session's screen reader: {err}");
                    self.serves = false;
                }
            }
        }
        if let Some(aloud) = &mut self.aloud {
            aloud.tell(readers);
        }
    }

    /// The connection of the screen reader, to wait on, if it has one.
    pub fn aloud_waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.aloud.as_ref()?.waited_on()
    }

    /// What the screen reader of session `number` has said, and whether it
    /// has another text screen shown. A window server that hung up, or
    /// wrote what is no line of a reader's, is handed no other connection
    /// until one says that it serves.
    pub fn hear_aloud(&mut self, number: Number) -> Heard {
        let Some(aloud) = &mut self.aloud else { return Heard::default() };
        let heard = aloud.hear();
        if aloud.is_gone() {
            eprintln!("sessiond: the screen reader of session {number} is heard no more");
            (self.aloud, self.serves) = (None, false);
        }
        heard
    }

    /// The text screen the session's reader last had a braille display
    /// show, if it had one shown.
    pub fn text_screen(&self) -> Option<&Screen> {
        self.aloud.as_ref()?.screen()
    }

    /// Passes on `typed`, what a braille display typed or the console it
    /// asked for, to the window server.
    pub fn pass(&mut self, typed: Told) {
        if let Some(aloud) = &mut self.aloud {
            aloud.pass(typed);
        }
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

    use display::loan::reader::Speech;
    use display::screen_link::Why;
    use screen_loan::Borrowed;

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
        let says = |serial| {
            let (terminal, administrator) = (false, false);
            Says::Run { serial, terminal, administrator, launcher: None, activation: None }
        };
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

    /// A link, and its window server's end, which keeps a descriptor.
    fn linked() -> (Link, LineLink) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (holder, _) = UnixStream::pair().unwrap();
        let link = Link::new(40, OwnedFd::from(ours), OwnedFd::from(holder)).unwrap();
        let windowd = LineLink::new("desktop", "sessiond".into(), OwnedFd::from(theirs)).unwrap();
        (link, windowd.keeping_fds(1))
    }

    /// Takes in the connection for the screen reader that came to `windowd`.
    fn read_over(windowd: &mut LineLink) -> Borrowed {
        assert_eq!(windowd.hear(), ["reader comes"]);
        let mut borrowed = Borrowed::none();
        borrowed.read_over(windowd.take_fd().unwrap()).unwrap();
        borrowed
    }

    const SPEECH: Readers = Readers { speech: true, braille: false };

    #[test]
    fn a_window_server_is_handed_a_way_to_speak_only_while_something_reads() {
        let (mut link, mut windowd) = linked();
        // None serves yet, or nothing reads: nothing is handed over.
        link.read_by(SPEECH);
        link.served();
        link.read_by(Readers::default());
        assert_eq!(windowd.hear(), [""; 0]);
        assert!(link.aloud_waited_on().is_none());
        link.read_by(SPEECH);
        let mut borrowed = read_over(&mut windowd);
        assert_eq!(borrowed.hear(0), [Told::Reader(SPEECH)]);
        // It has its own, and is handed no other.
        link.read_by(SPEECH);
        assert_eq!(windowd.hear(), [""; 0]);
        borrowed.say(Speech::Now("hello".to_owned()));
        assert_eq!(link.hear_aloud(40).speech, [Speech::Now("hello".to_owned())]);
        // Nothing reads any more: it is hung up on, until something does.
        link.read_by(Readers::default());
        assert_eq!(borrowed.hear(0), [Told::Reader(Readers::default())]);
        assert_eq!(link.hear_aloud(40), Heard::default());
        link.read_by(SPEECH);
        read_over(&mut windowd);
    }

    #[test]
    fn the_window_server_after_one_that_ended_has_a_way_to_speak_of_its_own() {
        let (mut link, mut windowd) = linked();
        link.served();
        link.read_by(SPEECH);
        // The first ends, and its end of the connection with it.
        drop(read_over(&mut windowd));
        assert!(soon(|| {
            link.hear_aloud(40);
            link.aloud_waited_on().is_none()
        }));
        link.read_by(SPEECH);
        assert_eq!(windowd.hear(), [""; 0]);
        link.served();
        link.read_by(SPEECH);
        assert_eq!(read_over(&mut windowd).hear(0), [Told::Reader(SPEECH)]);
    }

    #[test]
    fn a_window_server_that_writes_more_than_a_reader_may_speaks_no_more() {
        let (mut link, mut windowd) = linked();
        link.served();
        link.read_by(SPEECH);
        assert_eq!(windowd.hear(), ["reader comes"]);
        let mut end = UnixStream::from(windowd.take_fd().unwrap());
        end.write_all(b"power off\n").unwrap();
        assert_eq!(link.hear_aloud(40), Heard::default());
        assert!(link.aloud_waited_on().is_none());
        // It is handed no other for having asked.
        link.read_by(SPEECH);
        assert_eq!(windowd.hear(), [""; 0]);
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
