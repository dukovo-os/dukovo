// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu as lines of text, for the serial ports and the firmware's text
//! console (design 3.6.5 and 3.6.7).
//!
//! [`frame`] turns the menu's state, and what the program knows beside it,
//! into a [`Frame`]: at most 80 columns of ASCII, the chosen row marked with
//! `>` and flagged for reverse video. The program draws a frame by moving
//! the cursor to each row that changed since the last one, so a countdown
//! redraws one line a second and nothing is cleared (AMT's Serial-over-LAN
//! is slow). A graphical drawer reads the same [`Menu`] and the same
//! [`words`] instead. When a screen reads wrong, compare the frame in this
//! file's tests with what the port shows.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::menu::{Menu, Part, Row, Screen};
use crate::words::{self, Fixed, Form};

/// The columns a line may use, which every terminal has.
pub const WIDTH: usize = 80;

/// The spaces before each line's text.
const INDENT: &str = "  ";

/// A row of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The text, with no line end.
    pub text: String,
    /// Whether it is the chosen row, drawn in reverse video.
    pub chosen: bool,
}

/// What the screen shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The rows, from the top.
    pub lines: Vec<Line>,
    /// Where the cursor is, as row and column, on the edit screen.
    pub cursor: Option<(usize, usize)>,
}

/// The could-not-start screen's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped<'a> {
    /// What could not start.
    pub title: &'a str,
    /// Why, as the stub or the firmware said.
    pub reason: &'a str,
    /// What starts next.
    pub next: &'a str,
    /// Whether what starts next is the previous version.
    pub previous: bool,
}

/// What a frame is made from.
pub struct Scene<'a> {
    /// The menu's state.
    pub menu: &'a Menu<'a>,
    /// On the start-trouble screen, how many starts in a row were not seen
    /// through.
    pub starts: u8,
    /// The lines above the menu's rows: what the plan says, or why the last
    /// start failed.
    pub notices: &'a [String],
    /// On the could-not-start screen, what it says.
    pub stopped: Option<&'a Stopped<'a>>,
}

/// The screen for `scene`: no rows at all while the menu is hidden.
#[must_use]
pub fn frame(scene: &Scene<'_>) -> Frame {
    let menu = scene.menu;
    let mut frame = Frame::default();
    match menu.screen() {
        Screen::Hidden => return frame,
        Screen::Menu => {
            frame.say(Fixed::SerialHeading.text());
            frame.notices(scene.notices);
            frame.rows(menu.rows(), menu.selected());
        }
        Screen::Troubleshooting => {
            frame.say(Fixed::Troubleshooting.text());
            frame.rows(menu.rows(), menu.selected());
        }
        Screen::StartTrouble => {
            frame.say(&words::did_not_finish(scene.starts));
            frame.say(Fixed::NothingChanged.text());
            frame.blank();
            frame.rows(menu.rows(), menu.selected());
        }
        Screen::CouldNotStart => {
            if let Some(stopped) = scene.stopped {
                frame.say(&words::could_not_start(stopped.title));
                frame.say(stopped.reason);
                frame.blank();
                let seconds = menu.seconds_left().unwrap_or(0);
                frame.say(&words::next_starts_in(stopped.next, stopped.previous, seconds));
                frame.blank();
            }
            frame.rows(menu.rows(), menu.selected());
        }
        Screen::Edit => {
            frame.edit(menu, &scene.menu.rows()[menu.selected()].title);
            frame.footer(menu);
            return frame;
        }
    }
    frame.footer(menu);
    frame
}

impl Frame {
    fn blank(&mut self) {
        self.lines.push(Line { text: String::new(), chosen: false });
    }

    /// A line of text, cut to the width and indented.
    fn say(&mut self, text: &str) {
        let text = format!("{INDENT}{}", cut(text, WIDTH - INDENT.len()));
        self.lines.push(Line { text, chosen: false });
    }

    /// Text that may be longer than a line, broken between words.
    fn notices(&mut self, notices: &[String]) {
        for notice in notices {
            for line in wrap(notice, WIDTH - INDENT.len()) {
                self.say(&line);
            }
        }
        if !notices.is_empty() {
            self.blank();
        }
    }

    fn rows(&mut self, rows: &[Row], selected: usize) {
        for (index, row) in rows.iter().enumerate() {
            let more = if row.opens_list { " >" } else { "" };
            let room = WIDTH - INDENT.len() - 2 - more.len();
            let title = format!("{}{more}", cut(&row.title, room));
            let chosen = index == selected;
            let marker = if chosen { '>' } else { ' ' };
            let text = format!("{INDENT}{marker} {title}");
            let text = if chosen { format!("{text:<width$}", width = WIDTH - 2) } else { text };
            self.lines.push(Line { text, chosen });
        }
    }

    /// The hint and the countdown, or the note that replaces the hint.
    fn footer(&mut self, menu: &Menu<'_>) {
        let Some(hint) = menu.hint() else { return };
        self.blank();
        let said = menu.note().map_or_else(|| hint.text(Form::Serial), |note| note.text());
        let countdown = menu.seconds_left().map_or_else(String::new, |seconds| {
            words::countdown(seconds, menu.screen() == Screen::StartTrouble, Form::Serial)
        });
        self.say(&format!("{said}{countdown}"));
    }

    /// The edit line: the words before the flags, the flags in brackets, the
    /// words after them, broken at the width, with the cursor in place.
    fn edit(&mut self, menu: &Menu<'_>, title: &str) {
        self.say(Fixed::StartOptions.text());
        self.say(&words::edit_subtitle(title));
        self.blank();
        let Some(line) = menu.edit_line() else { return };
        let (before, after) = (line.before(), line.after());
        let flags =
            if line.flags().is_empty() { Fixed::NoReleaseFlags.text() } else { line.flags() };
        let flags = format!("[{flags}]");
        let text = format!("{before} {flags} {after}");
        let (part, offset) = line.cursor();
        let at = match part {
            Part::Before => offset,
            Part::After => before.chars().count() + 1 + flags.chars().count() + 1 + offset,
        };
        let room = WIDTH - INDENT.len();
        let first = self.lines.len();
        let characters: Vec<char> = text.chars().collect();
        for piece in characters.chunks(room) {
            let text: String = piece.iter().collect();
            self.lines.push(Line { text: format!("{INDENT}{text}"), chosen: false });
        }
        // A cursor at the end of a full row is on the row after it.
        while self.lines.len() <= first + at / room {
            self.lines.push(Line { text: String::from(INDENT), chosen: false });
        }
        self.cursor = Some((first + at / room, INDENT.len() + at % room));
    }
}

/// `text` shortened to `room` columns, with `...` where it was cut.
fn cut(text: &str, room: usize) -> String {
    if text.chars().count() <= room {
        return String::from(text);
    }
    let kept: String = text.chars().take(room.saturating_sub(3)).collect();
    format!("{kept}...")
}

/// `text` broken between words into lines of at most `room` columns. A word
/// longer than a line is cut.
fn wrap(text: &str, room: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let word = cut(word, room);
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > room {
            lines.push(core::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;
    use crate::menu::{Effect, Key};
    use crate::plan::tests::World;
    use crate::plan::{Attempt, Plan};

    fn shown() -> Plan {
        let mut world = World::new();
        world.shift_held = true;
        world.windows = true;
        world.plan()
    }

    fn texts(frame: &Frame) -> Vec<&str> {
        frame.lines.iter().map(|line| line.text.as_str()).collect()
    }

    fn scene<'a>(menu: &'a Menu<'a>, notices: &'a [String]) -> Scene<'a> {
        Scene { menu, starts: 1, notices, stopped: None }
    }

    #[test]
    fn the_menu_lists_its_rows_with_the_chosen_one_marked_and_the_countdown_below() {
        let plan = shown();
        let (menu, _) = Menu::open(&plan);
        let frame = frame(&scene(&menu, &[]));
        let lines = texts(&frame);
        assert_eq!(lines[0], "  Dukovo start menu");
        assert_eq!(lines[1], "  > Dukovo Server 1.2.1".to_string() + &" ".repeat(78 - 23));
        assert_eq!(lines[2], "    Dukovo Server 1.2.0, previous version (Dec 20)");
        assert!(lines.contains(&"    Windows Boot Manager"));
        assert!(lines.contains(&"    Troubleshooting >"));
        let last = lines.last().unwrap();
        assert_eq!(*last, "  Up/Down choose, Enter start, Right more, e edit. Starts in 5 s.");
        assert_eq!(frame.lines.iter().filter(|line| line.chosen).count(), 1);
        assert!(frame.lines[1].chosen);
        assert_eq!(frame.cursor, None);
    }

    #[test]
    fn every_line_is_ascii_and_fits_the_width_on_every_screen() {
        let plan = shown();
        let (mut menu, _) = Menu::open(&plan);
        let mut frames = Vec::new();
        frames.push(frame(&scene(&menu, &[])));
        menu.key(Key::Down);
        menu.key(Key::Down);
        menu.key(Key::Down);
        menu.key(Key::Enter);
        frames.push(frame(&scene(&menu, &[])));
        menu.key(Key::Esc);
        menu.key(Key::Home);
        menu.key(Key::Char('e'));
        frames.push(frame(&scene(&menu, &[])));
        for frame in frames {
            for line in &frame.lines {
                assert!(line.text.is_ascii() && line.text.len() <= WIDTH, "{:?}", line.text);
            }
        }
    }

    #[test]
    fn a_hidden_menu_has_no_lines() {
        let plan = World::new().plan();
        let (menu, effect) = Menu::open(&plan);
        assert_eq!(effect, Effect::Nothing);
        assert_eq!(frame(&scene(&menu, &[])), Frame::default());
    }

    #[test]
    fn notices_are_wrapped_above_the_rows() {
        let plan = shown();
        let (menu, _) = Menu::open(&plan);
        let long = String::from(Fixed::SettingsMissing.text());
        let notices = [long, String::from("Short.")];
        let frame = frame(&scene(&menu, &notices));
        let lines = texts(&frame);
        assert_eq!(
            lines[1],
            "  This computer's start settings are missing: Repair startup on an install stick"
        );
        assert_eq!(lines[2], "  puts them back");
        assert_eq!(lines[3], "  Short.");
        assert_eq!(lines[4], "");
        assert!(lines[5].starts_with("  > "));
    }

    #[test]
    fn the_start_trouble_screen_says_how_many_starts_and_starts_normally() {
        let mut world = World::new();
        world.copies[0] = world.copies[0]
            .map(|state| slots::state::State { boot: Some(slots::state::Slot::A), ..state });
        let plan = world.plan();
        let (menu, _) = Menu::open(&plan);
        let frame = frame(&Scene { menu: &menu, starts: 2, notices: &[], stopped: None });
        let lines = texts(&frame);
        assert_eq!(lines[0], "  Dukovo did not finish starting the last 2 times");
        assert_eq!(lines[1], "  Nothing has been changed. Pick what to try:");
        assert!(lines.last().unwrap().ends_with("Starts normally in 10 s."), "{lines:?}");
    }

    #[test]
    fn the_could_not_start_screen_names_what_failed_and_what_starts_next() {
        let plan = shown();
        let next = plan.after_failure(Attempt::Slot(slots::state::Slot::A));
        let (menu, _) = Menu::failed(&plan, &next);
        let stopped = Stopped {
            title: "Dukovo Server 1.2.1",
            reason: "Not Found",
            next: "Dukovo Server 1.2.0",
            previous: true,
        };
        let frame = frame(&Scene { menu: &menu, starts: 1, notices: &[], stopped: Some(&stopped) });
        let lines = texts(&frame);
        assert_eq!(lines[0], "  Dukovo Server 1.2.1 could not start");
        assert_eq!(lines[1], "  Not Found");
        assert_eq!(lines[3], "  Dukovo Server 1.2.0, the previous version, starts in 10 s.");
        assert!(lines[5].starts_with("  > Start Dukovo Server 1.2.0 now"));
        assert_eq!(lines[6], "    Show the menu");
        assert_eq!(lines.len(), 7);
    }

    #[test]
    fn the_edit_screen_shows_the_flags_in_brackets_and_puts_the_cursor_at_the_end() {
        let plan = shown();
        let (mut menu, _) = Menu::open(&plan);
        menu.key(Key::Char('e'));
        let frame = frame(&scene(&menu, &[]));
        let lines = texts(&frame);
        assert_eq!(lines[0], "  Start options");
        assert_eq!(lines[1], "  Dukovo Server 1.2.1, for this start only. Nothing is saved.");
        let edit = lines[3..lines.len() - 2].concat();
        assert!(edit.contains("[release flags: none]"), "{edit}");
        assert!(edit.contains("slot=a") && edit.contains("nokaslr"), "{edit}");
        let (row, column) = frame.cursor.unwrap();
        assert_eq!(row, lines.len() - 3);
        assert_eq!(column, lines[row].len());
        assert_eq!(lines.last().unwrap(), &"  Left/Right move, Enter start once, Esc back.");
    }

    #[test]
    fn a_long_edit_line_breaks_at_the_width_and_the_cursor_follows() {
        let plan = shown();
        let (mut menu, _) = Menu::open(&plan);
        menu.key(Key::Char('e'));
        for _ in 0..200 {
            menu.key(Key::Char('x'));
        }
        let frame = frame(&scene(&menu, &[]));
        let (row, column) = frame.cursor.unwrap();
        assert!(row > 3);
        assert_eq!(frame.lines[row].text.len(), column);
        assert!(frame.lines.iter().all(|line| line.text.len() <= WIDTH));
    }

    #[test]
    fn a_title_longer_than_the_line_is_cut_with_dots() {
        assert_eq!(cut("short", 10), "short");
        assert_eq!(cut("0123456789abc", 10), "0123456...");
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghijkl", 8), ["abcde..."]);
        assert!(wrap("   ", 8).is_empty());
    }

    #[test]
    fn secure_boot_shows_its_note_in_place_of_the_hint() {
        let mut world = World::new();
        world.shift_held = true;
        world.secure_boot = true;
        let plan = world.plan();
        let (mut menu, _) = Menu::open(&plan);
        menu.key(Key::Char('e'));
        let frame = frame(&scene(&menu, &[]));
        let last = frame.lines.last().unwrap();
        assert!(last.text.starts_with("  Start options cannot be changed while Secure Boot is on"));
    }
}
