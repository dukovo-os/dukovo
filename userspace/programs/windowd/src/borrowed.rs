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
//!
//! When the connection ends, as when consoled is started again, the
//! desktop keeps the screens, and asks the consoled that is there to
//! stand in its console again (ADR 0849): on consoled's other socket,
//! with a descriptor of its holder to lend to ([`lendable`]), a second after the
//! connection went and then ever more slowly ([`Retry`]). Once consoled
//! lets it, that connection is the loan's as the first was. A consoled
//! that refuses is not asked again.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use display::loan::{self, Answer, Ask, LINE_MAX, SOCKET, STANDS, Stands, Told};
use radix_abi::capability::Rights;
use sysapi::{kernel, net};

use crate::retry::Retry;

/// The most reads of consoled's connection in one turn of the loop. It
/// writes a line when a prompt comes or goes, so one read has them all,
/// and what a read leaves wakes the next wait.
const READS_MOST: usize = 4;

/// A copy of the description `holder` of the desktop's holder of the
/// screens for consoled to lend the screens to. The display layer lets
/// a program lend to a description it may read, so the copy can be
/// read and passed on and no more: less than consoled has of the
/// description it makes for a first loan.
///
/// # Errors
///
/// When the kernel makes no copy, as with no place left for one.
pub fn lendable(holder: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    kernel::narrowed(holder, Rights::READ.union(Rights::COPY)).map_err(kernel::io_error)
}

/// The loan.
#[derive(Debug)]
pub struct Borrowed {
    /// The connection to consoled, until consoled ends.
    consoled: Option<UnixStream>,
    /// The console the desktop stands in.
    console: u32,
    /// What consoled wrote of a line that is not whole yet.
    line: Vec<u8>,
    /// Where consoled is asked to let the desktop stand in its console
    /// again.
    stands: PathBuf,
    /// The connection it was asked on, until it answers.
    asking: Option<UnixStream>,
    /// When it is next asked, while the connection is gone.
    retry: Retry,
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
                Ok((Borrowed::over(consoled, console, Path::new(STANDS)), holder))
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

    /// The loan of a desktop that stands in `console`, over the
    /// connection `consoled`, which asks at `stands` to stand there
    /// again.
    fn over(consoled: UnixStream, console: u32, stands: &Path) -> Borrowed {
        Borrowed {
            consoled: Some(consoled),
            console,
            line: Vec::new(),
            stands: stands.to_owned(),
            asking: None,
            retry: Retry::none(),
        }
    }

    /// The connection, to wait on: it is readable when consoled wrote a
    /// line, answered, or ended.
    pub fn consoled(&self) -> Option<BorrowedFd<'_>> {
        self.consoled.as_ref().or(self.asking.as_ref()).map(AsFd::as_fd)
    }

    /// When consoled is next asked to let the desktop stand in its
    /// console again, on the monotonic clock, while the connection is
    /// gone.
    pub fn due(&self) -> Option<u64> {
        self.retry.due()
    }

    /// Asks consoled to let the desktop stand in its console again, if
    /// that is due at `now_ns`. `holder` gives a descriptor of the
    /// desktop's holder of the screens for consoled to lend them to
    /// ([`lendable`]). The answer is read when it comes
    /// ([`Borrowed::hear`]).
    pub fn stand_again(&mut self, now_ns: u64, holder: impl FnOnce() -> io::Result<OwnedFd>) {
        if !self.retry.is_due(now_ns) {
            return;
        }
        let asked = holder().and_then(|holder| {
            let consoled = net::connect_now(&self.stands)?;
            let line = Stands(self.console).line();
            net::send_with_fds(&consoled, line.as_bytes(), &[holder.as_fd()])?;
            Ok(consoled)
        });
        match asked {
            Ok(consoled) => {
                self.asking = Some(consoled);
                self.retry.tried();
            }
            // Not there yet, or not one that hears this.
            Err(_) => self.retry.failed(now_ns),
        }
    }

    /// Reads consoled's answer to [`Borrowed::stand_again`], at
    /// `now_ns`. Returns what it wrote after an answer that lets the
    /// desktop stand, which is the loan's connection from then on.
    fn answered(&mut self, now_ns: u64) -> Vec<u8> {
        let Some(mut asking) = self.asking.take() else { return Vec::new() };
        let mut bytes = [0u8; 4 * LINE_MAX];
        let read = match asking.read(&mut bytes) {
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                self.asking = Some(asking);
                return Vec::new();
            }
            // It ended before it answered.
            Err(_) => 0,
            Ok(read) => read,
        };
        // The answer is a few bytes, which come whole.
        let (answer, rest) = match bytes[..read].iter().position(|&byte| byte == b'\n') {
            Some(end) => (str::from_utf8(&bytes[..end]).unwrap_or_default(), &bytes[end + 1..read]),
            None => ("", &[][..]),
        };
        if Stands::parse(answer) == Some(Stands(self.console)) {
            eprintln!("desktop: the desktop stands in console {} again", self.console);
            (self.consoled, self.retry) = (Some(asking), Retry::none());
            return rest.to_vec();
        }
        if Answer::parse(answer) == Some(Answer::Refused) {
            eprintln!(
                "desktop: consoled does not let the desktop stand in console {} again: the \
                 consoles show when the desktop ends",
                self.console
            );
            self.retry = Retry::none();
        } else {
            // Another program stands in a console, or this consoled
            // ended too.
            self.retry.failed(now_ns);
        }
        Vec::new()
    }

    /// Reads what consoled wrote, at `now_ns`, and returns what it
    /// told.
    ///
    /// When consoled ended, or wrote what is no line of its, the
    /// connection is closed. The desktop keeps the screens, and the
    /// consoled that starts in its place stands under it
    /// (radix-display(2), STAND_UNDER), and is asked to let the desktop
    /// stand in its console again. The prompts of the consoled that
    /// ended are gone with it, so nothing is asked for.
    pub fn hear(&mut self, now_ns: u64) -> Vec<Told> {
        let after_answer = self.answered(now_ns);
        let Some(consoled) = &self.consoled else { return Vec::new() };
        let mut told = Vec::new();
        let mut ended = false;
        match loan::said(&mut self.line, &after_answer, Told::parse) {
            Some(said) => told.extend(said),
            None => ended = true,
        }
        let mut bytes = [0u8; 4 * LINE_MAX];
        for _ in 0..READS_MOST {
            if ended {
                break;
            }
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
            eprintln!(
                "desktop: consoled is away: the desktop keeps the screens, and asks to stand in \
                 console {} again",
                self.console
            );
            (self.consoled, self.retry) = (None, Retry::away(now_ns));
            self.line.clear();
            told.push(Told::Prompt(None));
        }
        told
    }

    /// Whether the desktop is to give the screens back so that
    /// `console` shows, which this tells consoled. Not for the
    /// desktop's own console, and not while consoled is away: until one
    /// lets the desktop stand in its console again, none would lend
    /// the screens back.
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

    /// A loan whose consoled is the other end returned, of a desktop
    /// that stands in console 2 and asks nowhere to stand there again.
    fn lent() -> (Borrowed, UnixStream) {
        lent_at(Path::new("/nowhere/stands"))
    }

    /// As [`lent`], of a desktop that asks at `stands`.
    fn lent_at(stands: &Path) -> (Borrowed, UnixStream) {
        let (ours, consoled) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (Borrowed::over(ours, 2, stands), consoled)
    }

    #[test]
    fn consoled_s_lines_are_heard_as_they_come_and_its_end_asks_for_nothing() {
        let (mut borrowed, mut consoled) = lent();
        assert_eq!(borrowed.hear(0), []);
        consoled.write_all(b"prompt password\npro").unwrap();
        assert_eq!(borrowed.hear(0), [PASSWORD]);
        consoled.write_all(b"mpt none\nprompt question\n").unwrap();
        assert_eq!(borrowed.hear(0), [NOTHING, QUESTION]);
        assert!(borrowed.consoled().is_some());
        assert_eq!(borrowed.due(), None);
        // consoled ended with a prompt waiting: the prompt went with it.
        drop(consoled);
        assert_eq!(borrowed.hear(500), [NOTHING]);
        assert!(borrowed.consoled().is_none());
        assert_eq!(borrowed.hear(600), []);
        assert!(!borrowed.leaves_for(3).unwrap());
        // It is asked a second later to let the desktop stand again.
        assert_eq!(borrowed.due(), Some(500 + SECOND));
    }

    #[test]
    fn a_consoled_that_writes_what_is_no_line_of_its_is_heard_no_more() {
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(b"prompt password\nlent 2\nprompt password\n").unwrap();
        assert_eq!(borrowed.hear(0), [NOTHING]);
        assert!(borrowed.consoled().is_none());
        let (mut borrowed, mut consoled) = lent();
        consoled.write_all(&[b'p'; LINE_MAX]).unwrap();
        assert_eq!(borrowed.hear(0), [NOTHING]);
        assert!(borrowed.consoled().is_none());
    }

    /// A consoled that listens in a folder of the test's own, which is
    /// gone with it.
    struct Consoled {
        folder: PathBuf,
        stands: std::os::unix::net::UnixListener,
    }

    impl Consoled {
        fn new(test: &str) -> Consoled {
            let folder =
                std::env::temp_dir().join(format!("windowd-stands-{}-{test}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let stands = std::os::unix::net::UnixListener::bind(folder.join("stands")).unwrap();
            Consoled { folder, stands }
        }

        fn path(&self) -> PathBuf {
            self.folder.join("stands")
        }

        /// The program that asked, the line it wrote, and whether a
        /// descriptor came with it.
        fn asked(&self) -> (UnixStream, String, bool) {
            let (asker, _) = self.stands.accept().unwrap();
            let mut line = [0u8; LINE_MAX];
            let mut passed = Vec::new();
            let read = net::receive_with_fds(&asker, &mut line, &mut passed, 1).unwrap();
            (asker, String::from_utf8_lossy(&line[..read]).into_owned(), !passed.is_empty())
        }
    }

    impl Drop for Consoled {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// A descriptor in the place of one that names the holder.
    fn holder() -> io::Result<OwnedFd> {
        Ok(OwnedFd::from(UnixStream::pair()?.0))
    }

    /// Fails if `holder` is asked for: no try is due.
    fn no_holder() -> io::Result<OwnedFd> {
        panic!("consoled is asked when no try is due")
    }

    const SECOND: u64 = 1_000_000_000;

    #[test]
    fn the_desktop_stands_in_its_console_again_under_the_consoled_that_is_there() {
        let again = Consoled::new("again");
        let (mut borrowed, consoled) = lent_at(&again.path());
        drop(consoled);
        assert_eq!(borrowed.hear(0), [NOTHING]);
        // Not before the second is over.
        borrowed.stand_again(SECOND - 1, no_holder);
        borrowed.stand_again(SECOND, holder);
        let (mut asker, line, with_holder) = again.asked();
        assert_eq!((line.as_str(), with_holder), ("stands 2\n", true));
        // The answer is waited for, and nothing else is tried.
        assert!(borrowed.consoled().is_some());
        assert_eq!(borrowed.due(), None);
        assert_eq!(borrowed.hear(SECOND), []);
        assert!(!borrowed.leaves_for(3).unwrap());
        // It may, and a password is asked for at once.
        asker.write_all(b"stands 2\nprompt password\npro").unwrap();
        assert_eq!(borrowed.hear(2 * SECOND), [PASSWORD]);
        asker.write_all(b"mpt none\n").unwrap();
        assert_eq!(borrowed.hear(2 * SECOND), [NOTHING]);
        assert_eq!(borrowed.due(), None);
        // The connection is the loan's: the desktop leaves for a
        // console on it.
        assert!(borrowed.leaves_for(3).unwrap());
        let mut line = [0u8; LINE_MAX];
        let read = asker.read(&mut line).unwrap();
        assert_eq!(&line[..read], b"console 3\n");
        // And when this consoled ends too, the next is asked.
        drop(asker);
        assert_eq!(borrowed.hear(10 * SECOND), [NOTHING]);
        assert_eq!(borrowed.due(), Some(11 * SECOND));
    }

    #[test]
    fn a_consoled_that_is_away_or_busy_is_asked_ever_more_slowly_and_one_that_refuses_no_more() {
        let again = Consoled::new("busy");
        let (mut borrowed, consoled) = lent_at(&again.path());
        drop(consoled);
        borrowed.hear(0);
        // Another program stands in a console.
        borrowed.stand_again(SECOND, holder);
        let (mut asker, ..) = again.asked();
        asker.write_all(b"busy\n").unwrap();
        assert_eq!(borrowed.hear(SECOND), []);
        assert!(borrowed.consoled().is_none());
        assert_eq!(borrowed.due(), Some(3 * SECOND));
        // It ends before it answers.
        borrowed.stand_again(3 * SECOND, holder);
        drop(again.asked());
        assert_eq!(borrowed.hear(3 * SECOND), []);
        assert_eq!(borrowed.due(), Some(7 * SECOND));
        // It answers another console than the desktop's.
        borrowed.stand_again(7 * SECOND, holder);
        let (mut asker, ..) = again.asked();
        asker.write_all(b"stands 3\n").unwrap();
        assert_eq!(borrowed.hear(7 * SECOND), []);
        assert_eq!(borrowed.due(), Some(15 * SECOND));
        // No holder to name, and nothing listens.
        borrowed.stand_again(15 * SECOND, || Err(io::Error::other("no descriptor is left")));
        assert_eq!(borrowed.due(), Some(31 * SECOND));
        let path = again.path();
        drop(again);
        borrowed.stand_again(31 * SECOND, holder);
        assert_eq!(borrowed.due(), Some(63 * SECOND));
        // It refuses: that is its last word.
        let refuses = Consoled {
            folder: path.parent().unwrap().to_owned(),
            stands: {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::os::unix::net::UnixListener::bind(&path).unwrap()
            },
        };
        borrowed.stand_again(63 * SECOND, holder);
        let (mut asker, ..) = refuses.asked();
        asker.write_all(b"refused\n").unwrap();
        assert_eq!(borrowed.hear(63 * SECOND), []);
        assert_eq!(borrowed.due(), None);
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
