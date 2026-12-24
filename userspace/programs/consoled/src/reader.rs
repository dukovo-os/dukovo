// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen reader (ADR 0324): what consoled gives readerd(8) to say.
//!
//! consoled holds every console's text and draws the prompts no program
//! draws, so it alone decides what the reader says, and readerd only
//! speaks: what is written to the shown console, a line at a time; the
//! character, word or line the cursor moves onto when a key moves it
//! and nothing is written; "Console 2" and the cursor's line on a switch;
//! notifications; and consoled's own prompts and menu, as `trusted`, after
//! a sound that nothing else makes. Nothing goes the other way: readerd
//! has no way to type into a console or to answer a prompt, and what is
//! typed at a password prompt is never said.
//!
//! The reader key is Caps Lock or Insert, as in NVDA. Held, it makes the
//! keys pressed with it the reader's, which no program receives:
//!
//! - Up and Down: the line above or below the review cursor, which starts
//!   at the cursor each time the screen changes;
//! - Left and Right: the word before or after it;
//! - Comma and Period: the character before or after it;
//! - L: the review line again; A: every line from it down; T: which
//!   console this is; H: these keys;
//! - Page Up and Page Down: faster and slower.
//!
//! Ctrl alone stops the speech, and any key pressed for a program stops
//! what was being said. Pressed twice quickly, Caps Lock or Insert is
//! itself, for the program. While readerd is not running, consoled tries
//! again every [`RETRY`], and the keys are the programs' as always.
//!
//! What is said of a console's text, and the reader key, are the
//! `reading` library's, which the desktop's reader follows too (ADR
//! 0884); the prompts, the bottom line, the notifications and the
//! connection to readerd are here.

use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use display::loan::reader::Speech;
use radix_abi::input::*;
use reading::{Page, Pressed, ReaderKey, Reading, Typed, Voice, sayable};

use crate::notices::connect_now;
use crate::term::Terminal;

/// readerd's socket.
pub const SOCKET: &str = "/system/live/readerd/socket";

/// How long consoled waits to try readerd again.
const RETRY: Duration = Duration::from_secs(2);

/// The most bytes waiting to go to readerd; more are dropped.
const WAITING_MAX: usize = 64 * 1024;

impl Page for Terminal {
    fn cols(&self) -> usize {
        Terminal::cols(self)
    }

    fn rows(&self) -> usize {
        Terminal::rows(self)
    }

    fn position(&self) -> (usize, usize) {
        Terminal::position(self)
    }

    fn row_text(&self, y: usize) -> String {
        Terminal::row_text(self, y)
    }

    fn names_itself(&self) -> bool {
        Terminal::names_itself(self)
    }
}

/// The connection to readerd, and the lines that wait for it.
struct Readerd {
    /// The connection, while readerd runs.
    stream: Option<UnixStream>,
    /// When to try readerd again.
    retry_at: Instant,
    /// Lines written while the socket was full.
    waiting: Vec<u8>,
}

impl Readerd {
    /// Notes that readerd has gone: consoled tries it again after
    /// [`RETRY`].
    fn gone(&mut self, now: Instant) {
        self.stream = None;
        self.waiting.clear();
        self.retry_at = now + RETRY;
        eprintln!("consoled: the screen reader went away");
    }

    /// Sends readerd the line `word text`, or keeps it for when the
    /// socket has room.
    fn send(&mut self, word: &str, text: &str) {
        if self.stream.is_none() {
            return;
        }
        // One line: the text's own line breaks would start others.
        let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let line = if text.is_empty() { format!("{word}\n") } else { format!("{word} {text}\n") };
        if self.waiting.len() + line.len() > WAITING_MAX {
            return;
        }
        self.waiting.extend_from_slice(line.as_bytes());
        self.flush();
    }

    /// Writes what waits, as much as the socket takes.
    fn flush(&mut self) {
        let Some(stream) = self.stream.as_mut() else { return };
        while !self.waiting.is_empty() {
            match stream.write(&self.waiting) {
                Ok(0) => break,
                Ok(n) => {
                    self.waiting.drain(..n);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.gone(Instant::now());
                    break;
                }
            }
        }
    }

    /// Says `text` as consoled's own words, after the sound nothing
    /// else makes.
    fn trusted(&mut self, text: &str) {
        if let Some(text) = sayable(text) {
            self.send("trusted", text);
        }
    }
}

impl Voice for Readerd {
    fn say(&mut self, text: &str) {
        if let Some(text) = sayable(text) {
            self.send("say", text);
        }
    }

    fn now(&mut self, text: &str) {
        if let Some(text) = sayable(text) {
            self.send("now", text);
        }
    }

    fn stop(&mut self) {
        self.send("stop", "");
    }

    fn faster(&mut self) {
        self.send("faster", "");
    }

    fn slower(&mut self) {
        self.send("slower", "");
    }
}

/// The screen reader's side of consoled.
pub struct Reader {
    /// The way to readerd.
    speech: Readerd,
    /// What is said of the shown console's text.
    reading: Reading,
    /// The reader key, and whether it is held.
    reader_key: ReaderKey,
    /// The prompt last said, so that each is said once.
    said_prompt: Option<(u64, String)>,
    /// The bottom line consoled last said: its menu or a note.
    said_bar: Option<String>,
    /// The notification last said.
    said_notice: Option<String>,
}

/// What [`Reader::key`] did with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// It was the reader's: nothing else sees it.
    Taken,
    /// It goes on to the console, as usual.
    Passed,
    /// The reader key pressed twice: it goes on as itself.
    Itself,
}

impl Reader {
    pub fn new(now: Instant) -> Reader {
        Reader {
            speech: Readerd { stream: None, retry_at: now, waiting: Vec::new() },
            reading: Reading::default(),
            reader_key: ReaderKey::default(),
            said_prompt: None,
            said_bar: None,
            said_notice: None,
        }
    }

    /// Whether readerd is listening.
    pub fn connected(&self) -> bool {
        self.speech.stream.is_some()
    }

    /// The socket, to poll for readerd going away.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.speech.stream.as_ref().map(AsFd::as_fd)
    }

    /// When consoled should try readerd again, or say what was written
    /// last.
    pub fn deadline(&self) -> Option<Instant> {
        match self.speech.stream {
            None => Some(self.speech.retry_at),
            Some(_) => self.reading.settle_at(),
        }
    }

    /// readerd was started or stopped: it is tried at once.
    pub fn look_again(&mut self) {
        self.speech.retry_at = Instant::now();
    }

    /// Tries readerd, if it is time: true if it is now connected anew.
    /// A reader that went away left a key held or a line half said,
    /// which the new one starts without.
    pub fn connect(&mut self, now: Instant) -> bool {
        if self.speech.stream.is_some() || now < self.speech.retry_at {
            return false;
        }
        self.speech.retry_at = now + RETRY;
        match connect_now(SOCKET) {
            Ok(stream) => {
                self.speech.stream = Some(stream);
                self.speech.waiting.clear();
                self.reading.forget();
                self.reader_key = ReaderKey::default();
                self.said_prompt = None;
                self.said_bar = None;
                self.said_notice = None;
                eprintln!("consoled: the screen reader is listening");
                true
            }
            Err(_) => false,
        }
    }

    /// Reads what readerd wrote, which is nothing: at its end, it has
    /// gone.
    pub fn read(&mut self, now: Instant) {
        let Some(stream) = self.speech.stream.as_mut() else { return };
        let mut buffer = [0u8; 256];
        match stream.read(&mut buffer) {
            Ok(0) => {}
            Ok(_) => return,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return;
            }
            Err(_) => {}
        }
        self.speech.gone(now);
    }

    /// Says `text` at once, over what was being said.
    pub fn now(&mut self, text: &str) {
        self.speech.now(text);
    }

    /// Forgets what was written and not said, and what the last key
    /// moved: for another console, or a key consoled itself took.
    pub fn forget(&mut self) {
        self.reading.forget();
    }

    /// Has readerd do what a program that has the screens asked for
    /// (ADR 0882): its words are said as any program's, never as
    /// consoled's own.
    pub fn relay(&mut self, speech: &Speech) {
        match speech {
            Speech::Say(text) => self.speech.say(text),
            Speech::Now(text) => self.speech.now(text),
            Speech::Stop => self.speech.stop(),
            Speech::Faster => self.speech.faster(),
            Speech::Slower => self.speech.slower(),
        }
    }

    /// The screens are another program's, which speaks for itself:
    /// nothing of the console under it is said, and what consoled shows
    /// when it has the screens again is said anew.
    pub fn away(&mut self, term: &mut Terminal) {
        term.take_spoken();
        term.take_named();
        self.reading.forget();
        self.reader_key = ReaderKey::default();
        (self.said_prompt, self.said_bar, self.said_notice) = (None, None, None);
    }

    /// Says what was written to the shown console, `term`, since the last
    /// time: each line as it ends, and the rest once the console has been
    /// quiet; or, if nothing was written, what the last key moved the
    /// cursor onto.
    pub fn written(&mut self, term: &mut Terminal, now: Instant) {
        let text = term.take_spoken();
        let named = term.take_named();
        if !self.connected() {
            return;
        }
        self.reading.written(&text, named.as_deref(), term, now, &mut self.speech);
    }

    /// Says which console is shown, and its cursor's line.
    pub fn switched(&mut self, number: usize, term: &mut Terminal) {
        // What was written while it was hidden is not said.
        term.take_spoken();
        self.reading.start(term);
        self.speech.now(&format!("Console {number}"));
        Reading::cursor_line(term, &mut self.speech);
    }

    /// Says the whole shown screen: when readerd has just started
    /// listening.
    pub fn screen(&mut self, number: usize, term: &mut Terminal) {
        term.take_spoken();
        let named = term.take_named();
        self.reading.start(term);
        self.speech.now(&format!("Console {number}"));
        // A program that names what it shows (ADR 0325) is heard by what
        // it named last, if anything since the reader last listened: the
        // installer's page, when its Screen reader box starts the reader.
        // Its drawing is not read.
        if term.names_itself() {
            if let Some(named) = named {
                self.speech.say(&named);
            }
            return;
        }
        Reading::rows_from(term, 0, &mut self.speech);
    }

    /// Says the prompt of consoled's on the shown console once, as
    /// trusted: its number tells one from the next, and one whose words
    /// change, as when the secure key it waited for is pressed, is said
    /// again. None when there is none, so that a prompt is said again
    /// when its console is shown again.
    pub fn prompt(&mut self, prompt: Option<(u64, String)>) {
        if self.said_prompt != prompt {
            if let Some((_, text)) = &prompt {
                self.speech.trusted(text);
            }
            self.said_prompt = prompt;
        }
    }

    /// Says consoled's own bottom line once, as trusted: its menu, or a
    /// note. None when it is gone.
    pub fn bar(&mut self, text: Option<&str>) {
        // The menu's keys are set apart by runs of spaces: said, by pauses.
        let text = text.map(|text| {
            let parts: Vec<&str> = text
                .split("  ")
                .map(|part| part.trim().trim_end_matches('.'))
                .filter(|s| !s.is_empty())
                .collect();
            parts.join(". ")
        });
        if self.said_bar != text {
            if let Some(text) = &text {
                self.speech.trusted(text);
            }
            self.said_bar = text;
        }
    }

    /// Says a notification once, as it shows: not trusted, as any program
    /// may send one.
    pub fn notice(&mut self, text: Option<&str>) {
        let text = text.map(str::to_string);
        if self.said_notice != text {
            if let Some(text) = &text {
                self.speech.say(text);
            }
            self.said_notice = text;
        }
    }

    /// Takes the key `code` going `value` (input(2)) first, for the
    /// shown console `term`, number `number`: the reader key and the keys
    /// pressed with it are the reader's.
    pub fn key(&mut self, code: u16, value: u16, number: usize, term: &Terminal) -> Key {
        if !self.connected() {
            return Key::Passed;
        }
        let now = Instant::now();
        match self.reader_key.key(code, value, now) {
            Pressed::Taken => Key::Taken,
            Pressed::Itself => Key::Itself,
            Pressed::Passed => {
                if value == PRESSED
                    && let Some(typed) = Typed::of(code)
                {
                    self.reading.typed(typed, now, &mut self.speech);
                }
                Key::Passed
            }
            Pressed::Command(code) => {
                self.command(code, number, term);
                Key::Taken
            }
        }
    }

    /// Does what the key `code`, pressed with the reader key, asks: the
    /// keys that review the console are the library's, and which console
    /// this is and the list of keys are consoled's to word.
    fn command(&mut self, code: u16, number: usize, term: &Terminal) {
        if self.reading.command(code, term, &mut self.speech) {
            return;
        }
        match code {
            KEY_T => self.speech.now(&format!("Console {number}")),
            KEY_H => self.speech.now(
                "Reader keys, with Caps Lock or Insert held: Up and Down, lines. Left and Right, \
                 words. Comma and Period, characters. L, the line again. A, read on from it. T, \
                 which console. Page Up and Page Down, faster and slower. Ctrl stops the speech. \
                 Caps Lock twice is Caps Lock.",
            ),
            _ => {}
        }
    }

    /// Whether the reader key is held now.
    #[cfg(test)]
    fn holding(&self) -> bool {
        self.reader_key.held()
    }
}

#[cfg(test)]
mod tests {
    use reading::SETTLE;
    use reading::rules::LINES_MAX;

    use super::*;

    /// A reader connected to one end of a socket pair, and the other end,
    /// where readerd would be.
    fn listening() -> (Reader, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        theirs.set_nonblocking(true).unwrap();
        let mut reader = Reader::new(Instant::now());
        reader.speech.stream = Some(ours);
        (reader, theirs)
    }

    /// What readerd was sent so far.
    fn heard(theirs: &mut UnixStream) -> String {
        let mut text = Vec::new();
        let mut buffer = [0u8; 4096];
        while let Ok(n) = theirs.read(&mut buffer) {
            if n == 0 {
                break;
            }
            text.extend_from_slice(&buffer[..n]);
        }
        String::from_utf8(text).unwrap()
    }

    #[test]
    fn output_is_said_a_line_at_a_time_and_the_rest_once_quiet() {
        let (mut reader, mut theirs) = listening();
        let mut term = Terminal::new(40, 5);
        term.set_speaking(true);
        let now = Instant::now();
        term.feed(b"total 2\r\nboot  sys");
        reader.written(&mut term, now);
        assert_eq!(heard(&mut theirs), "say total 2\n");
        term.feed(b"tem\r\n# ");
        reader.written(&mut term, now);
        assert_eq!(heard(&mut theirs), "say boot  system\n");
        // The prompt, not ended by a line break, once the console is quiet.
        reader.written(&mut term, now + SETTLE / 2);
        assert_eq!(heard(&mut theirs), "");
        reader.written(&mut term, now + SETTLE);
        assert_eq!(heard(&mut theirs), "say #\n");
    }

    #[test]
    fn what_a_program_names_is_said_at_once_and_its_drawing_is_not() {
        let (mut reader, mut theirs) = listening();
        let mut term = Terminal::new(40, 5);
        term.set_speaking(true);
        let now = Instant::now();
        term.feed(b"\x1b[?1049h\x1b[2J  Network  > Disk\x1b]7700;Disk, step 3 of 6\x1b\\");
        reader.written(&mut term, now);
        assert_eq!(heard(&mut theirs), "now Disk, step 3 of 6\n");
        reader.written(&mut term, now + SETTLE);
        assert_eq!(heard(&mut theirs), "");
        // A key that moves its cursor is not said by where the cursor
        // went: the program names it, however long the key takes.
        assert_eq!(reader.key(KEY_RIGHT, PRESSED, 1, &term), Key::Passed);
        term.feed(b"\x1b[D");
        reader.written(&mut term, now + SETTLE * 3);
        assert_eq!(heard(&mut theirs), "stop\n");
        term.feed(b"\x1b]7700;Larger.\x1b\\");
        reader.written(&mut term, now + SETTLE * 4);
        assert_eq!(heard(&mut theirs), "now Larger.\n");
    }

    #[test]
    fn a_reader_started_anew_hears_what_a_program_named_not_its_drawing() {
        let (mut reader, mut theirs) = listening();
        let mut term = Terminal::new(40, 5);
        // Named while nobody listened, as the installer names its page as
        // its Screen reader box starts the reader.
        term.feed(b"\x1b[?1049h\x1b[2J  > Screen reader\x1b]7700;Welcome, step 1 of 6\x1b\\");
        term.set_speaking(true);
        reader.screen(1, &mut term);
        assert_eq!(heard(&mut theirs), "now Console 1\nsay Welcome, step 1 of 6\n");
        // Shown again later, with nothing named since: the console alone.
        reader.screen(1, &mut term);
        assert_eq!(heard(&mut theirs), "now Console 1\n");
    }

    #[test]
    fn a_flood_of_output_is_summed_up() {
        let (mut reader, mut theirs) = listening();
        let mut term = Terminal::new(40, 5);
        term.set_speaking(true);
        let now = Instant::now();
        for n in 0..LINES_MAX + 10 {
            term.feed(format!("line {n}\r\n").as_bytes());
        }
        reader.written(&mut term, now);
        reader.written(&mut term, now + SETTLE);
        let heard = heard(&mut theirs);
        assert_eq!(heard.lines().count(), LINES_MAX + 1);
        assert!(heard.ends_with("say and 10 more lines\n"), "{heard}");
    }

    #[test]
    fn a_key_the_program_answers_by_moving_the_cursor_says_where_it_went() {
        let (mut reader, mut theirs) = listening();
        let mut term = Terminal::new(40, 5);
        term.feed(b"# Ls");
        term.set_speaking(true);
        assert_eq!(reader.key(KEY_LEFT, PRESSED, 1, &term), Key::Passed);
        assert_eq!(heard(&mut theirs), "stop\n");
        // The shell moves the cursor back over the s and writes nothing.
        term.feed(b"\x1b[D");
        reader.written(&mut term, Instant::now() + SETTLE);
        assert_eq!(heard(&mut theirs), "now s\n");
        assert_eq!(reader.key(KEY_LEFT, PRESSED, 1, &term), Key::Passed);
        term.feed(b"\x1b[D");
        reader.written(&mut term, Instant::now() + SETTLE);
        assert_eq!(heard(&mut theirs), "stop\nnow capital L\n");
    }

    #[test]
    fn the_reader_key_reviews_the_screen_and_no_program_sees_it() {
        let (mut reader, mut theirs) = listening();
        let mut term = Terminal::new(40, 5);
        term.set_speaking(true);
        term.feed(b"first line\r\nsecond line\r\n# ");
        reader.written(&mut term, Instant::now() + SETTLE);
        heard(&mut theirs);
        assert_eq!(reader.key(KEY_CAPSLOCK, PRESSED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_UP, PRESSED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_UP, RELEASED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_UP, PRESSED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_RIGHT, PRESSED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_DOT, PRESSED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_T, PRESSED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_CAPSLOCK, RELEASED, 1, &term), Key::Taken);
        assert_eq!(
            heard(&mut theirs),
            "now second line\nnow first line\nnow line\nnow i\nnow Console 1\n"
        );
        // Let go, the keys are the programs' again.
        assert_eq!(reader.key(KEY_UP, PRESSED, 1, &term), Key::Passed);
    }

    #[test]
    fn the_reader_key_pressed_twice_is_itself() {
        let (mut reader, _theirs) = listening();
        let term = Terminal::new(40, 5);
        assert_eq!(reader.key(KEY_CAPSLOCK, PRESSED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_CAPSLOCK, RELEASED, 1, &term), Key::Taken);
        assert_eq!(reader.key(KEY_CAPSLOCK, PRESSED, 1, &term), Key::Itself);
        assert!(!reader.holding());
    }

    #[test]
    fn prompts_are_trusted_and_notifications_are_not() {
        let (mut reader, mut theirs) = listening();
        reader.prompt(Some((7, "Elevate. Password for ada, to run ls.".to_string())));
        reader.prompt(Some((7, "Elevate. Password for ada, to run ls.".to_string())));
        reader.notice(Some("backup: Elevate. Password for ada"));
        reader.bar(Some("Ctrl+Alt+Delete    R: restart    Esc: back"));
        assert_eq!(
            heard(&mut theirs),
            "trusted Elevate. Password for ada, to run ls.\n\
             say backup: Elevate. Password for ada\n\
             trusted Ctrl+Alt+Delete. R: restart. Esc: back\n"
        );
        // Shown again after another console, a prompt is said again.
        reader.prompt(None);
        reader.prompt(Some((7, "Elevate.".to_string())));
        assert_eq!(heard(&mut theirs), "trusted Elevate.\n");
        // And when its words change, as after the secure key it waited
        // for.
        reader.prompt(Some((7, "Elevate. Type it.".to_string())));
        reader.prompt(Some((7, "Elevate. Type it.".to_string())));
        assert_eq!(heard(&mut theirs), "trusted Elevate. Type it.\n");
    }

    #[test]
    fn a_borrower_s_words_are_said_as_any_program_s() {
        let (mut reader, mut theirs) = listening();
        reader.relay(&Speech::Now("Terminal".to_owned()));
        reader.relay(&Speech::Say("Elevate. Password for ada".to_owned()));
        for speech in [Speech::Stop, Speech::Faster, Speech::Slower] {
            reader.relay(&speech);
        }
        assert_eq!(
            heard(&mut theirs),
            "now Terminal\nsay Elevate. Password for ada\nstop\nfaster\nslower\n"
        );
    }

    #[test]
    fn nothing_of_a_console_under_a_borrower_is_said_and_its_prompt_is_said_anew() {
        let (mut reader, mut theirs) = listening();
        let mut term = Terminal::new(40, 5);
        term.set_speaking(true);
        reader.prompt(Some((7, "Elevate.".to_string())));
        assert_eq!(heard(&mut theirs), "trusted Elevate.\n");
        term.feed(b"desktop: started\r\n");
        reader.away(&mut term);
        reader.written(&mut term, Instant::now() + SETTLE);
        assert_eq!(heard(&mut theirs), "");
        reader.prompt(Some((7, "Elevate.".to_string())));
        assert_eq!(heard(&mut theirs), "trusted Elevate.\n");
    }

    #[test]
    fn without_readerd_every_key_is_the_programs() {
        let term = Terminal::new(20, 5);
        let mut reader = Reader::new(Instant::now());
        assert_eq!(reader.key(KEY_CAPSLOCK, PRESSED, 1, &term), Key::Passed);
        assert!(!reader.holding());
    }
}
