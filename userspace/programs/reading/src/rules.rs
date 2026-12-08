// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader says of a page of text (ADR 0324): a
//! console's screen, or a terminal's in the desktop.
//!
//! A [`Reading`] is given what a program wrote, as a stream of text
//! with its line ends, and says each line as it ends and the rest once
//! the page has been quiet for [`SETTLE`]. When a key made the program
//! write nothing, it says what the key moved the cursor onto. A program
//! that names what has its focus (ADR 0325) is heard by those names,
//! and its drawing is not read.
//!
//! The reader's own keys move a review cursor over the page, which
//! starts at the page's cursor each time the page changes: lines with
//! Up and Down, words with Left and Right, characters with Comma and
//! Period.

use std::time::{Duration, Instant};

use radix_abi::input::*;

/// How long a page must be quiet before what was written last, a line
/// not yet ended, is said: a program's answer to a key, or its output,
/// comes in pieces.
pub const SETTLE: Duration = Duration::from_millis(80);

/// The most lines of output said at once: more are summed up, so that a
/// long listing does not keep the reader talking for minutes.
pub const LINES_MAX: usize = 40;

/// A page of text the reader reads: rows of characters and a cursor.
pub trait Page {
    /// How many columns the page has.
    fn cols(&self) -> usize;
    /// How many rows the page has.
    fn rows(&self) -> usize;
    /// The cursor's column and row, from 0.
    fn position(&self) -> (usize, usize);
    /// The text of row `y`.
    fn row_text(&self, y: usize) -> String;
    /// Whether the program names what has its focus (ADR 0325), so that
    /// what it draws is not read by its changes.
    fn names_itself(&self) -> bool;
}

/// The reader's way to readerd(8).
pub trait Voice {
    /// Says `text` after what is still to be said.
    fn say(&mut self, text: &str);
    /// Says `text` at once, over what was being said.
    fn now(&mut self, text: &str);
    /// Stops speaking.
    fn stop(&mut self);
    /// Speaks faster from now on.
    fn faster(&mut self);
    /// Speaks slower from now on.
    fn slower(&mut self);
}

/// What a key pressed for a program is to the reader: all it needs of
/// the key, and nothing of what was typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Ctrl alone: it stops the speech and is still Ctrl.
    Stop,
    /// A key that moves the cursor along its line, if the program
    /// writes nothing in answer: the character it lands on is said.
    Character,
    /// A key that moves the cursor to another line, or to an end of
    /// its own: the line is said.
    Line,
    /// Any other key: what was being said stops, and what the program
    /// writes in answer is said.
    Other,
}

impl Typed {
    /// What the key `code` is to the reader; nothing for Shift and Alt,
    /// which change what the next key types and nothing by themselves.
    pub fn of(code: u16) -> Option<Typed> {
        Some(match code {
            KEY_LEFTCTRL | KEY_RIGHTCTRL => Typed::Stop,
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT | KEY_LEFTALT | KEY_RIGHTALT => return None,
            KEY_LEFT | KEY_RIGHT | KEY_BACKSPACE | KEY_DELETE => Typed::Character,
            KEY_UP | KEY_DOWN | KEY_HOME | KEY_END => Typed::Line,
            _ => Typed::Other,
        })
    }
}

/// `line` with the blanks at its ends taken off, or None if nothing is
/// left to say.
pub fn sayable(line: &str) -> Option<&str> {
    let line = line.trim();
    (!line.is_empty() && line.chars().any(|c| !c.is_whitespace())).then_some(line)
}

/// The word of `line` at character `x`, and where it starts: the run of
/// non-blanks around it, or None on a blank.
fn word_at(line: &[char], x: usize) -> Option<(usize, String)> {
    if line.get(x).is_none_or(|c| c.is_whitespace()) {
        return None;
    }
    let start = (0..=x).rev().take_while(|&i| !line[i].is_whitespace()).last().unwrap_or(x);
    let end = (x..line.len()).take_while(|&i| !line[i].is_whitespace()).last().unwrap_or(x);
    Some((start, line[start..=end].iter().collect()))
}

/// How a character is said on its own: its name, for those eSpeak NG
/// would say nothing for.
fn character(c: char) -> String {
    match c {
        ' ' => "space".to_string(),
        '.' => "dot".to_string(),
        ',' => "comma".to_string(),
        '-' => "dash".to_string(),
        '/' => "slash".to_string(),
        '\\' => "backslash".to_string(),
        '|' => "bar".to_string(),
        '_' => "underscore".to_string(),
        '*' => "star".to_string(),
        '#' => "hash".to_string(),
        '~' => "tilde".to_string(),
        '$' => "dollar".to_string(),
        '"' => "quote".to_string(),
        '\'' => "apostrophe".to_string(),
        c if c.is_uppercase() => format!("capital {c}"),
        c => c.to_string(),
    }
}

/// Says a line at once, or "blank".
fn say_line(voice: &mut dyn Voice, line: &str) {
    voice.now(sayable(line).unwrap_or("blank"));
}

/// What the reader keeps of one page while it reads it.
#[derive(Debug, Default)]
pub struct Reading {
    /// The review cursor: a column and a row of the page.
    review: (usize, usize),
    /// The last key, if it may have moved the cursor: what it moved
    /// onto is said if the program writes nothing.
    pending: Option<Typed>,
    /// What was written to the page and not said yet: the end of a line,
    /// or more.
    partial: String,
    /// The lines said since the page was last quiet.
    burst: usize,
    /// When the page has been quiet long enough: what is not said yet is
    /// said then.
    settle_at: Option<Instant>,
}

impl Reading {
    /// When [`Reading::written`] is to be called next though nothing
    /// was written: the page will have been quiet for [`SETTLE`] then.
    pub fn settle_at(&self) -> Option<Instant> {
        self.settle_at
    }

    /// Forgets what was written and not said, and what the last key
    /// moved: for another page, or a key the program never got.
    pub fn forget(&mut self) {
        self.partial.clear();
        self.pending = None;
        self.burst = 0;
        self.settle_at = None;
    }

    /// Starts over on `page`: nothing waits to be said, and the review
    /// cursor is at the page's cursor.
    pub fn start(&mut self, page: &dyn Page) {
        self.forget();
        self.review = page.position();
    }

    /// Says what was written to `page` since the last time, `text`: each
    /// line as it ends, and the rest once the page has been quiet for
    /// [`SETTLE`]; or, if nothing was written, what the last key moved
    /// the cursor onto. `named` is what the program named since the
    /// last time (ADR 0325): it is said at once, over what was being
    /// said, and what the program drew with it is its own, and not read.
    pub fn written(
        &mut self,
        text: &str,
        named: Option<&str>,
        page: &dyn Page,
        now: Instant,
        voice: &mut dyn Voice,
    ) {
        if let Some(named) = named {
            self.start(page);
            if let Some(named) = sayable(named) {
                voice.now(named);
            }
            return;
        }
        if !text.is_empty() {
            self.review = page.position();
            self.partial.push_str(text);
            self.settle_at = Some(now + SETTLE);
            while let Some(end) = self.partial.find('\n') {
                let line: String = self.partial.drain(..=end).collect();
                self.line(&line, voice);
            }
        }
        if self.settle_at.is_none_or(|at| at > now) {
            return;
        }
        self.settle_at = None;
        let rest = std::mem::take(&mut self.partial);
        let moved = self.pending.take();
        if sayable(&rest).is_some() {
            self.line(&rest, voice);
        } else if let Some(moved) = moved
            && self.burst == 0
            // A program that names what it shows says where a key moved
            // to itself, after whatever the key has it do first.
            && !page.names_itself()
        {
            self.review = page.position();
            let (x, y) = self.review;
            let line: Vec<char> = page.row_text(y).chars().collect();
            match moved {
                Typed::Character => voice.now(&character(line.get(x).copied().unwrap_or(' '))),
                _ => say_line(voice, &line.iter().collect::<String>()),
            }
        }
        if self.burst > LINES_MAX {
            voice.say(&format!("and {} more lines", self.burst - LINES_MAX));
        }
        self.burst = 0;
    }

    /// Says a line written to the page, unless too many were said since
    /// it was last quiet.
    fn line(&mut self, line: &str, voice: &mut dyn Voice) {
        let Some(line) = sayable(line) else { return };
        self.burst += 1;
        if self.burst <= LINES_MAX {
            voice.say(line);
        }
    }

    /// Notes a key pressed at `now` for the program, which was `typed`
    /// to the reader. Ctrl alone stops the speech; any other key stops
    /// what was being said, and what the program writes in answer is
    /// said once it is quiet, or, if it writes nothing, what the cursor
    /// moved onto.
    pub fn typed(&mut self, typed: Typed, now: Instant, voice: &mut dyn Voice) {
        voice.stop();
        if typed == Typed::Stop {
            return;
        }
        self.pending = matches!(typed, Typed::Character | Typed::Line).then_some(typed);
        self.settle_at = Some(now + SETTLE);
    }

    /// Says the line the cursor of `page` is on, after what is being
    /// said: for a page that has just come into view.
    pub fn cursor_line(page: &dyn Page, voice: &mut dyn Voice) {
        let line = page.row_text(page.position().1);
        if let Some(line) = sayable(&line) {
            voice.say(line);
        }
    }

    /// Says every row of `page` from row `from` down, each after the
    /// one before.
    pub fn rows_from(page: &dyn Page, from: usize, voice: &mut dyn Voice) {
        for y in from..page.rows() {
            let line = page.row_text(y);
            if let Some(line) = sayable(&line) {
                voice.say(line);
            }
        }
    }

    /// Does what the key `code`, pressed with the reader key held, asks
    /// of `page`, and returns true; or returns false for a key that
    /// reviews no page, which is its caller's to answer: which page
    /// this is (T) and the list of keys (H) are worded by who reads.
    ///
    /// Up and Down say the line above or below the review cursor, Left
    /// and Right the word before or after it, Comma and Period the
    /// character; L says its line again and A every line from it down;
    /// Page Up and Page Down change the rate.
    pub fn command(&mut self, code: u16, page: &dyn Page, voice: &mut dyn Voice) -> bool {
        let (cols, rows) = (page.cols(), page.rows());
        let (x, y) = self.review;
        let line: Vec<char> = page.row_text(y.min(rows.saturating_sub(1))).chars().collect();
        match code {
            KEY_UP | KEY_DOWN => self.line_beside(code == KEY_UP, page, voice),
            KEY_LEFT | KEY_RIGHT => {
                let starts = (0..line.len()).filter(|&i| {
                    !line[i].is_whitespace() && (i == 0 || line[i - 1].is_whitespace())
                });
                let found = if code == KEY_LEFT {
                    starts.rev().find(|&s| s < x)
                } else {
                    starts.into_iter().find(|&s| s > x)
                };
                match found.and_then(|s| word_at(&line, s)) {
                    Some((start, word)) => {
                        self.review = (start, y);
                        voice.now(&word);
                    }
                    None => {
                        voice.now(if code == KEY_LEFT { "start of line" } else { "end of line" });
                    }
                }
            }
            KEY_COMMA | KEY_DOT => {
                let beside = if code == KEY_COMMA { x.checked_sub(1) } else { Some(x + 1) };
                match beside.filter(|&x| x < cols) {
                    Some(x) => {
                        self.review = (x, y);
                        voice.now(&character(line.get(x).copied().unwrap_or(' ')));
                    }
                    None => {
                        voice.now(if code == KEY_COMMA { "start of line" } else { "end of line" });
                    }
                }
            }
            KEY_L => say_line(voice, &line.iter().collect::<String>()),
            KEY_A => {
                voice.stop();
                Reading::rows_from(page, y, voice);
            }
            KEY_PAGEUP => voice.faster(),
            KEY_PAGEDOWN => voice.slower(),
            _ => return false,
        }
        true
    }

    /// Moves the review cursor to the start of the line above it, or
    /// below, and says that line; at the page's edge, says so.
    fn line_beside(&mut self, above: bool, page: &dyn Page, voice: &mut dyn Voice) {
        let y = self.review.1;
        let y = if above {
            let Some(y) = y.checked_sub(1) else { return voice.now("top") };
            y
        } else {
            if y + 1 >= page.rows() {
                return voice.now("bottom");
            }
            y + 1
        };
        self.review = (0, y);
        say_line(voice, &page.row_text(y));
    }

    /// Where the review cursor is: a column and a row of the page.
    pub fn review(&self) -> (usize, usize) {
        self.review
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of fixed rows, and a voice that keeps what it is given as
    /// readerd's lines.
    struct Sheet {
        rows: Vec<&'static str>,
        cursor: (usize, usize),
        names_itself: bool,
    }

    impl Page for Sheet {
        fn cols(&self) -> usize {
            40
        }
        fn rows(&self) -> usize {
            self.rows.len()
        }
        fn position(&self) -> (usize, usize) {
            self.cursor
        }
        fn row_text(&self, y: usize) -> String {
            self.rows[y].to_string()
        }
        fn names_itself(&self) -> bool {
            self.names_itself
        }
    }

    #[derive(Default)]
    struct Heard(String);

    impl Voice for Heard {
        fn say(&mut self, text: &str) {
            self.0 += &format!("say {text}\n");
        }
        fn now(&mut self, text: &str) {
            self.0 += &format!("now {text}\n");
        }
        fn stop(&mut self) {
            self.0 += "stop\n";
        }
        fn faster(&mut self) {
            self.0 += "faster\n";
        }
        fn slower(&mut self) {
            self.0 += "slower\n";
        }
    }

    impl Heard {
        fn take(&mut self) -> String {
            std::mem::take(&mut self.0)
        }
    }

    fn sheet(rows: &[&'static str], cursor: (usize, usize)) -> Sheet {
        Sheet { rows: rows.to_vec(), cursor, names_itself: false }
    }

    #[test]
    fn words_are_found_around_a_column() {
        let line: Vec<char> = "ls -l /system".chars().collect();
        assert_eq!(word_at(&line, 0), Some((0, "ls".to_string())));
        assert_eq!(word_at(&line, 1), Some((0, "ls".to_string())));
        assert_eq!(word_at(&line, 4), Some((3, "-l".to_string())));
        assert_eq!(word_at(&line, 12), Some((6, "/system".to_string())));
        assert_eq!(word_at(&line, 2), None);
        assert_eq!(word_at(&line, 40), None);
    }

    #[test]
    fn characters_are_named_where_speech_would_skip_them() {
        assert_eq!(character(' '), "space");
        assert_eq!(character('A'), "capital A");
        assert_eq!(character('a'), "a");
        assert_eq!(character('/'), "slash");
    }

    #[test]
    fn nothing_is_said_of_blanks() {
        assert_eq!(sayable("   "), None);
        assert_eq!(sayable("  # ls "), Some("# ls"));
    }

    #[test]
    fn text_is_said_a_line_at_a_time_and_the_rest_once_quiet() {
        let page = sheet(&["total 2", "boot  system", "# "], (2, 2));
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        let now = Instant::now();
        reading.written("total 2\nboot  sys", None, &page, now, &mut heard);
        assert_eq!(heard.take(), "say total 2\n");
        reading.written("tem\n# ", None, &page, now, &mut heard);
        assert_eq!(heard.take(), "say boot  system\n");
        reading.written("", None, &page, now + SETTLE / 2, &mut heard);
        assert_eq!(heard.take(), "");
        assert_eq!(reading.settle_at(), Some(now + SETTLE));
        reading.written("", None, &page, now + SETTLE, &mut heard);
        assert_eq!(heard.take(), "say #\n");
        assert_eq!(reading.settle_at(), None);
    }

    #[test]
    fn a_flood_of_text_is_summed_up() {
        let page = sheet(&["# "], (2, 0));
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        let now = Instant::now();
        for n in 0..LINES_MAX + 10 {
            reading.written(&format!("line {n}\n"), None, &page, now, &mut heard);
        }
        reading.written("", None, &page, now + SETTLE, &mut heard);
        let heard = heard.take();
        assert_eq!(heard.lines().count(), LINES_MAX + 1);
        assert!(heard.ends_with("say and 10 more lines\n"), "{heard}");
    }

    #[test]
    fn a_key_answered_by_a_move_alone_says_what_the_cursor_is_on() {
        let page = sheet(&["# Ls"], (3, 0));
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        let now = Instant::now();
        reading.typed(Typed::Character, now, &mut heard);
        assert_eq!(heard.take(), "stop\n");
        reading.written("", None, &page, now + SETTLE, &mut heard);
        assert_eq!(heard.take(), "now s\n");
        reading.typed(Typed::Line, now, &mut heard);
        reading.written("", None, &page, now + SETTLE, &mut heard);
        assert_eq!(heard.take(), "stop\nnow # Ls\n");
        // A key that moves nothing says nothing once the page is quiet.
        reading.typed(Typed::Other, now, &mut heard);
        reading.written("", None, &page, now + SETTLE, &mut heard);
        assert_eq!(heard.take(), "stop\n");
    }

    #[test]
    fn modifiers_do_not_cut_the_speech_but_ctrl_stops_it() {
        for modifier in [KEY_LEFTSHIFT, KEY_RIGHTSHIFT, KEY_LEFTALT, KEY_RIGHTALT] {
            assert_eq!(Typed::of(modifier), None);
        }
        assert_eq!(Typed::of(KEY_RIGHTCTRL), Some(Typed::Stop));
        assert_eq!(Typed::of(KEY_BACKSPACE), Some(Typed::Character));
        assert_eq!(Typed::of(KEY_END), Some(Typed::Line));
        assert_eq!(Typed::of(KEY_A), Some(Typed::Other));
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        reading.typed(Typed::Stop, Instant::now(), &mut heard);
        assert_eq!(heard.take(), "stop\n");
        assert_eq!(reading.settle_at(), None);
    }

    #[test]
    fn what_a_program_names_is_said_at_once_and_a_move_in_it_is_not() {
        let mut page = sheet(&["  Network  > Disk"], (4, 0));
        page.names_itself = true;
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        let now = Instant::now();
        reading.written("Network Disk", Some("Disk, step 3 of 6"), &page, now, &mut heard);
        assert_eq!(heard.take(), "now Disk, step 3 of 6\n");
        reading.written("", None, &page, now + SETTLE, &mut heard);
        assert_eq!(heard.take(), "");
        reading.typed(Typed::Character, now, &mut heard);
        reading.written("", None, &page, now + SETTLE * 3, &mut heard);
        assert_eq!(heard.take(), "stop\n");
    }

    #[test]
    fn the_review_keys_walk_lines_words_and_characters() {
        let page = sheet(&["first line", "second line", "# "], (2, 2));
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        reading.start(&page);
        assert!(reading.command(KEY_UP, &page, &mut heard));
        assert!(reading.command(KEY_UP, &page, &mut heard));
        assert!(reading.command(KEY_UP, &page, &mut heard));
        assert_eq!(heard.take(), "now second line\nnow first line\nnow top\n");
        assert!(reading.command(KEY_RIGHT, &page, &mut heard));
        assert!(reading.command(KEY_RIGHT, &page, &mut heard));
        assert!(reading.command(KEY_DOT, &page, &mut heard));
        assert!(reading.command(KEY_COMMA, &page, &mut heard));
        assert!(reading.command(KEY_LEFT, &page, &mut heard));
        assert!(reading.command(KEY_LEFT, &page, &mut heard));
        assert_eq!(
            heard.take(),
            "now line\nnow end of line\nnow i\nnow l\nnow first\nnow start of line\n"
        );
        assert_eq!(reading.review(), (0, 0));
        assert!(reading.command(KEY_L, &page, &mut heard));
        assert!(reading.command(KEY_A, &page, &mut heard));
        assert_eq!(heard.take(), "now first line\nstop\nsay first line\nsay second line\nsay #\n");
        assert!(reading.command(KEY_DOWN, &page, &mut heard));
        assert!(reading.command(KEY_DOWN, &page, &mut heard));
        assert!(reading.command(KEY_DOWN, &page, &mut heard));
        assert_eq!(heard.take(), "now second line\nnow #\nnow bottom\n");
    }

    #[test]
    fn the_rate_keys_reach_the_voice_and_other_keys_are_the_callers() {
        let page = sheet(&["# "], (2, 0));
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        assert!(reading.command(KEY_PAGEUP, &page, &mut heard));
        assert!(reading.command(KEY_PAGEDOWN, &page, &mut heard));
        assert_eq!(heard.take(), "faster\nslower\n");
        assert!(!reading.command(KEY_T, &page, &mut heard));
        assert!(!reading.command(KEY_H, &page, &mut heard));
        assert_eq!(heard.take(), "");
    }

    #[test]
    fn a_blank_line_is_said_as_blank() {
        let page = sheet(&["", "# "], (2, 1));
        let (mut reading, mut heard) = (Reading::default(), Heard::default());
        reading.start(&page);
        assert!(reading.command(KEY_UP, &page, &mut heard));
        assert_eq!(heard.take(), "now blank\n");
    }
}
