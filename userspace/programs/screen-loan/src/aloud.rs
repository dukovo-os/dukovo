// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond's end of the connection of a screen session's screen reader
//! (ADR 1188).
//!
//! consoled hears one borrower, sessiond, and knows of no session behind
//! it. So sessiond passes on what a session's reader has said and shown
//! in braille, while that session has the screens, and tells its window
//! server who reads and what a braille display typed. Each window server
//! has a connection of its own for it, made when something begins to read
//! ([`Aloud::pair`]) and hung up when nothing does; its other end is the
//! window server's [`Borrowed`](crate::Borrowed).
//!
//! The lines are the loan's ([`display::loan`]), but only those of the
//! reader: a window server that writes another, for a console, the
//! machine's power or the reader's service, is hung up on. Nothing here
//! says whose words are passed on, which is sessiond's to know.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use display::loan::reader::{Readers, Rows, Screen, Speech};
use display::loan::{self, ASK_MAX, Ask, Told};

/// The most reads in one turn of the loop: what a read leaves wakes the
/// next wait, so a window server that writes without end keeps sessiond
/// from nothing else.
const READS_MOST: usize = 8;

/// The most things to be said that one hearing gives; the oldest are
/// dropped for more, as consoled drops them.
const SPEECH_MOST: usize = 64;

/// What a window server's reader wants of the person's reader.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// What it has said, in its order.
    pub speech: Vec<Speech>,
    /// Whether it has another text screen for a braille display
    /// ([`Aloud::screen`]).
    pub shows: bool,
}

/// sessiond's end of the connection.
#[derive(Debug)]
pub struct Aloud {
    /// The connection, until either end hangs up.
    stream: Option<UnixStream>,
    /// What the window server wrote of a line that is not whole yet.
    line: Vec<u8>,
    /// The rows of the text screen it is writing.
    rows: Rows,
    /// The text screen it last had shown. It sends one once, and
    /// sessiond shows it each time the session comes to the front.
    screen: Option<Screen>,
    /// Who it was last told reads.
    told: Readers,
}

impl Aloud {
    /// A connection that has said nothing yet, and the end of it that is
    /// the window server's.
    ///
    /// # Errors
    ///
    /// What socketpair(2) and fcntl(2) fail with.
    pub fn pair() -> io::Result<(Aloud, OwnedFd)> {
        let (ours, theirs) = UnixStream::pair()?;
        ours.set_nonblocking(true)?;
        let aloud = Aloud {
            stream: Some(ours),
            line: Vec::new(),
            rows: Rows::default(),
            screen: None,
            told: Readers::default(),
        };
        Ok((aloud, theirs.into()))
    }

    /// The connection, to wait on, until either end hung up.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// Whether either end hung up.
    pub fn is_gone(&self) -> bool {
        self.stream.is_none()
    }

    /// The text screen the window server last had a braille display show,
    /// if a display is there and it had one shown.
    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    /// Tells the window server that `readers` read, if that is not what it
    /// was last told. One that reads nothing now is told when this is
    /// called again.
    pub fn tell(&mut self, readers: Readers) {
        if readers == self.told || !self.write(Told::Reader(readers)) {
            return;
        }
        self.told = readers;
        if !readers.braille {
            // What a display that left showed is not shown the next.
            self.screen = None;
        }
    }

    /// Passes on `typed`, a key of a braille display or the console the
    /// display asks for. A window server that reads nothing now misses it,
    /// as it would a key of a keyboard.
    pub fn pass(&mut self, typed: Told) {
        self.write(typed);
    }

    /// Writes the line that says `told`, and returns whether it was
    /// taken. A line that is taken in part says nothing of where the next
    /// one starts, so the connection ends with it.
    fn write(&mut self, told: Told) -> bool {
        let Some(mut stream) = self.stream.as_ref() else { return false };
        let line = told.line();
        match stream.write(line.as_bytes()) {
            Ok(wrote) if wrote == line.len() => true,
            Ok(_) => {
                self.stream = None;
                false
            }
            // Full for now; or hung up, which the next hearing finds.
            Err(_) => false,
        }
    }

    /// Reads what the window server wrote. The connection ends when the
    /// window server hung up, or wrote what is no line of a reader.
    pub fn hear(&mut self) -> Heard {
        let mut heard = Heard::default();
        let Some(mut stream) = self.stream.as_ref() else { return heard };
        let mut bytes = [0u8; ASK_MAX];
        for _ in 0..READS_MOST {
            let goes_on = match stream.read(&mut bytes) {
                Ok(0) => false,
                Ok(read) => {
                    let asks = loan::said(&mut self.line, &bytes[..read], ASK_MAX, Ask::parse);
                    asks.is_some_and(|asks| {
                        asks.into_iter().all(|ask| match ask {
                            Ask::Speech(speech) => {
                                heard.speech.push(speech);
                                true
                            }
                            Ask::Braille(shape) => {
                                self.rows.start(shape);
                                true
                            }
                            Ask::Row(row) => match self.rows.row(&row) {
                                Ok(whole) => {
                                    heard.shows |= whole.is_some();
                                    self.screen = whole.or(self.screen.take());
                                    true
                                }
                                Err(_) => false,
                            },
                            Ask::Console(_) | Ask::Show | Ask::Power(_) | Ask::Reader(_) => false,
                        })
                    })
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => false,
            };
            if !goes_on {
                self.stream = None;
                break;
            }
        }
        let over = heard.speech.len().saturating_sub(SPEECH_MOST);
        heard.speech.drain(..over);
        heard
    }
}

#[cfg(test)]
mod tests {
    use display::loan::reader::{Named, Shape, Typed};

    use super::*;
    use crate::Borrowed;

    const SPEECH: Readers = Readers { speech: true, braille: false };
    const BOTH: Readers = Readers { speech: true, braille: true };

    /// Both ends: sessiond's, and the window server's, which was told that
    /// `readers` read.
    fn read_by(readers: Readers) -> (Aloud, Borrowed) {
        let (mut aloud, theirs) = Aloud::pair().unwrap();
        let mut borrowed = Borrowed::none();
        borrowed.read_over(theirs).unwrap();
        aloud.tell(readers);
        assert_eq!(borrowed.hear(0), [Told::Reader(readers)]);
        (aloud, borrowed)
    }

    /// sessiond's end, and the window server's as a bare socket.
    fn bare() -> (Aloud, UnixStream) {
        let (aloud, theirs) = Aloud::pair().unwrap();
        (aloud, UnixStream::from(theirs))
    }

    #[test]
    fn what_a_session_has_said_and_shown_comes_through_whole_and_in_its_order() {
        let (mut aloud, mut borrowed) = read_by(BOTH);
        borrowed.say(Speech::Now("Notes, window".to_owned()));
        borrowed.say(Speech::Say("Save, button".to_owned()));
        let screen = Screen::of(&["Save, button".to_owned()], 3, 0);
        borrowed.show(&screen);
        let said = ["Notes, window", "Save, button"].map(str::to_owned);
        let [now, say] = said;
        let heard = Heard { speech: vec![Speech::Now(now), Speech::Say(say)], shows: true };
        assert_eq!(aloud.hear(), heard);
        assert_eq!(aloud.screen(), Some(&screen));
        // Nothing more came, and the screen is there to be shown again.
        assert_eq!(aloud.hear(), Heard::default());
        assert_eq!(aloud.screen(), Some(&screen));
        assert!(!aloud.is_gone());
    }

    #[test]
    fn a_session_is_told_who_reads_once_for_each_change() {
        let (mut aloud, mut borrowed) = read_by(SPEECH);
        aloud.tell(SPEECH);
        assert_eq!(borrowed.hear(0), []);
        aloud.tell(BOTH);
        aloud.tell(SPEECH);
        assert_eq!(borrowed.hear(0), [Told::Reader(BOTH), Told::Reader(SPEECH)]);
    }

    #[test]
    fn a_text_screen_goes_with_the_display_it_was_for() {
        let (mut aloud, mut borrowed) = read_by(BOTH);
        borrowed.show(&Screen::of(&["Save".to_owned()], 0, 0));
        assert!(aloud.hear().shows);
        aloud.tell(SPEECH);
        assert_eq!(aloud.screen(), None);
    }

    #[test]
    fn the_keys_of_a_braille_display_and_its_console_reach_the_window_server() {
        let (mut aloud, mut borrowed) = read_by(BOTH);
        let typed = Typed { key: Named::Enter, shift: false, ctrl: true, alt: false };
        aloud.pass(Told::Key(typed));
        aloud.pass(Told::Console(2));
        assert_eq!(borrowed.hear(0), [Told::Key(typed), Told::Console(2)]);
    }

    #[test]
    fn a_session_that_asks_for_more_than_a_reader_may_is_hung_up_on() {
        for line in ["console 1", "show", "power off", "reader on", "prompt none", "row a"] {
            let (mut aloud, mut theirs) = bare();
            writeln!(theirs, "now before\n{line}\nnow after").unwrap();
            let heard = aloud.hear();
            assert!(aloud.is_gone() && aloud.waited_on().is_none(), "{line}");
            assert!(!heard.speech.contains(&Speech::Now("after".to_owned())), "{line}");
            assert_eq!(aloud.hear(), Heard::default());
        }
        let (mut aloud, mut theirs) = bare();
        theirs.write_all(&[b'n'; ASK_MAX]).unwrap();
        aloud.hear();
        assert!(aloud.is_gone(), "a line without an end");
    }

    #[test]
    fn of_a_flood_the_newest_are_heard_and_the_rest_waits_for_the_next_turn() {
        let (mut aloud, mut theirs) = bare();
        for number in 0..=SPEECH_MOST {
            writeln!(theirs, "say {number}").unwrap();
        }
        let heard = aloud.hear();
        assert_eq!(heard.speech.len(), SPEECH_MOST);
        assert_eq!(heard.speech[0], Speech::Say("1".to_owned()));
        // More than the reads of one turn take.
        let most = READS_MOST * ASK_MAX;
        theirs.write_all("stop\n".repeat(most / 5 + 200).as_bytes()).unwrap();
        aloud.hear();
        assert_ne!(aloud.hear(), Heard::default());
    }

    #[test]
    fn a_hang_up_ends_it_at_either_end() {
        let (aloud, mut borrowed) = read_by(SPEECH);
        drop(aloud);
        assert_eq!(borrowed.hear(0), [Told::Reader(Readers::default())]);
        let (mut aloud, borrowed) = read_by(SPEECH);
        drop(borrowed);
        assert_eq!(aloud.hear(), Heard::default());
        assert!(aloud.is_gone());
        // Telling it more does no harm.
        aloud.tell(BOTH);
        aloud.pass(Told::Console(1));
        assert_eq!(aloud.screen(), None);
    }

    #[test]
    fn a_screen_that_is_not_whole_is_not_shown() {
        let (mut aloud, mut theirs) = bare();
        let shape = Ask::Braille(Shape::of(4, 2, 0, 0).unwrap()).line();
        theirs.write_all(format!("{shape}row one\n").as_bytes()).unwrap();
        assert_eq!((aloud.hear().shows, aloud.screen()), (false, None));
        theirs.write_all(b"row two and more\n").unwrap();
        assert!(aloud.hear().shows);
        assert_eq!(aloud.screen().unwrap().rows, ["one", "two "]);
    }
}
