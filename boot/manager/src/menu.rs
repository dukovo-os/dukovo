// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu's state: which list shows, which row is chosen, the countdown
//! and what each key does (design 3.6.4 and 3.6.5), as a state machine with
//! time passed in.
//!
//! The program reads keys and the clock, calls [`Menu::key`] and
//! [`Menu::tick`], and does what the [`Effect`] says: draw the rows named,
//! draw a screen, or start. Drawing reads the state through the accessors.
//! The same state serves the screen and the serial ports' text menu.
//!
//! The screens are the menu, Troubleshooting, the start-trouble screen, the
//! could-not-start screen and the edit line. Before any of them the menu may
//! be hidden for a second: nothing is drawn, and Esc, F4 or Shift shows it.
//!
//! With speech on (design 1.2 step 1c, 2), the menu always shows, and its
//! countdown is at least [`SPOKEN_WAIT_SECONDS`] and is held until the
//! program says the first announcement has ended ([`Menu::announced`]), so
//! that a person who cannot see the screen hears what will start and has
//! time to choose. Ctrl+Alt+S is [`Key::Speech`] on every screen, which
//! changes nothing here: the program turns speech on or off and tells the
//! menu with [`Menu::set_speech`].
//! When keys do something unexpected, compare the state with the key
//! sequence in `menu/tests.rs`: each key has its test.

use alloc::string::String;
use alloc::vec::Vec;
use core::mem;

use crate::plan::{EditRefused, Entry, Item, Next, Plan, Show};
use crate::words::{self, Fixed, Hint};

mod edit;

pub use edit::{Changed, EditLine, MAX_LENGTH, Part};

#[cfg(test)]
mod tests;

/// A key, as the keyboard or a serial port gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Enter.
    Enter,
    /// Esc.
    Esc,
    /// F4.
    F4,
    /// Shift held down.
    ShiftHeld,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// A character.
    Char(char),
    /// Ctrl+Alt+S: speech on or off.
    Speech,
}

/// What shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Nothing, for the hidden second.
    Hidden,
    /// The top level of the menu.
    Menu,
    /// The Troubleshooting list.
    Troubleshooting,
    /// The start-trouble screen.
    StartTrouble,
    /// The could-not-start screen.
    CouldNotStart,
    /// The edit line.
    Edit,
}

/// A line of the list that shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The words.
    pub title: String,
    /// The key that starts it at once.
    pub hotkey: Option<char>,
    /// Whether it opens a list of its own, which the line marks with `>`.
    pub opens_list: bool,
}

/// What the program draws again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redraw {
    /// The row that was chosen and the one that is now.
    Rows {
        /// The row left.
        was: usize,
        /// The row chosen.
        now: usize,
    },
    /// The hint line: the countdown or a note changed.
    Footer,
    /// The edit line.
    Line,
    /// The whole screen: a row changed and the countdown stopped with it.
    All,
}

/// What a key or a tick asks of the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect<'a> {
    /// Nothing.
    Nothing,
    /// Draw again.
    Redraw(Redraw),
    /// Draw the screen, from the accessors.
    Open(Screen),
    /// Start.
    Start(Chosen<'a>),
    /// Turn speech on, or off if it is on.
    Speech,
}

/// What starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen<'a> {
    /// An entry of the plan: `Plan::start` of its action.
    Entry(&'a Entry),
    /// An entry with the words of the edit line: `Plan::start_edited`.
    Edited(&'a Entry, crate::plan::Edit),
    /// What the could-not-start screen announced.
    Next,
}

/// A line shown in place of the hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// Start options cannot be changed while Secure Boot is on.
    SecureBoot,
}

impl Note {
    /// The words.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Note::SecureBoot => Fixed::SecureBootNote.text(),
        }
    }
}

/// The menu's state.
#[derive(Debug)]
pub struct Menu<'a> {
    plan: &'a Plan,
    screen: Screen,
    entries: &'a [Entry],
    rows: Vec<Row>,
    selected: usize,
    parent: usize,
    wait_ms: Option<u32>,
    line: Option<(EditLine, &'a Entry, Screen)>,
    note: Option<Note>,
    /// Whether the countdown waits for the first announcement to end.
    held: bool,
}

/// The shortest countdown while speech is on, counted from the end of the
/// first announcement.
pub const SPOKEN_WAIT_SECONDS: u32 = 10;

fn rows_of(entries: &[Entry]) -> Vec<Row> {
    entries
        .iter()
        .map(|entry| Row {
            title: entry.title.clone(),
            hotkey: entry.hotkey,
            opens_list: matches!(entry.item, Item::Submenu(_)),
        })
        .collect()
}

const fn seconds_of(ms: u32) -> u32 {
    ms.div_ceil(1000)
}

impl<'a> Menu<'a> {
    /// The menu at the start, and what to do first: nothing while hidden,
    /// the screen when it shows, or the default's start when there is no
    /// wait at all.
    #[must_use]
    pub fn open(plan: &'a Plan) -> (Menu<'a>, Effect<'a>) {
        Menu::open_with(plan, false)
    }

    /// [`Menu::open`], and with `speaking` the menu shows in each case, and
    /// a countdown is held and at least [`SPOKEN_WAIT_SECONDS`].
    #[must_use]
    pub fn open_with(plan: &'a Plan, speaking: bool) -> (Menu<'a>, Effect<'a>) {
        let mut menu = Menu::on(plan, Screen::Menu, &plan.entries, plan.default);
        let show = match plan.show {
            Show::Now if speaking => Show::Menu { timeout: 0 },
            Show::Hidden { seconds } if speaking => Show::Menu { timeout: seconds },
            show => show,
        };
        let effect = match (show, &plan.trouble) {
            (Show::Now, _) => menu.start_selected(),
            (Show::Wait, _) => Effect::Open(Screen::Menu),
            (Show::Hidden { seconds }, _) => {
                menu.screen = Screen::Hidden;
                menu.wait_ms = Some(seconds.saturating_mul(1000));
                Effect::Nothing
            }
            (Show::Menu { timeout }, Some(trouble)) => {
                menu.go(Screen::StartTrouble, &trouble.entries, trouble.default);
                menu.wait(timeout)
            }
            (Show::Menu { timeout }, None) => {
                menu.wait(timeout);
                Effect::Open(Screen::Menu)
            }
        };
        if speaking {
            menu.hold();
        }
        (menu, effect)
    }

    /// The screen after a start returned: what [`Plan::after_failure`] said.
    #[must_use]
    pub fn failed(plan: &'a Plan, next: &Next) -> (Menu<'a>, Effect<'a>) {
        Menu::failed_with(plan, next, false)
    }

    /// [`Menu::failed`], and with `speaking` a countdown is held as
    /// [`Menu::open_with`] holds it.
    #[must_use]
    pub fn failed_with(plan: &'a Plan, next: &Next, speaking: bool) -> (Menu<'a>, Effect<'a>) {
        let (mut menu, effect) = Menu::failed_screen(plan, next);
        if speaking {
            menu.hold();
        }
        (menu, effect)
    }

    fn failed_screen(plan: &'a Plan, next: &Next) -> (Menu<'a>, Effect<'a>) {
        let mut menu = Menu::on(plan, Screen::Menu, &plan.entries, plan.default);
        match next {
            Next::Menu { default, seconds } => {
                menu.selected = *default;
                if let Some(seconds) = seconds {
                    menu.wait(*seconds);
                }
                (menu, Effect::Open(Screen::Menu))
            }
            Next::Start { title, seconds, .. } => {
                menu.screen = Screen::CouldNotStart;
                menu.entries = &[];
                menu.rows = [words::start_now(title), String::from(Fixed::ShowTheMenu.text())]
                    .into_iter()
                    .map(|title| Row { title, hotkey: None, opens_list: false })
                    .collect();
                menu.selected = 0;
                menu.wait(*seconds);
                (menu, Effect::Open(Screen::CouldNotStart))
            }
        }
    }

    fn on(plan: &'a Plan, screen: Screen, entries: &'a [Entry], selected: usize) -> Menu<'a> {
        Menu {
            plan,
            screen,
            entries,
            rows: rows_of(entries),
            selected,
            parent: 0,
            wait_ms: None,
            line: None,
            note: None,
            held: false,
        }
    }

    fn go(&mut self, screen: Screen, entries: &'a [Entry], selected: usize) {
        self.screen = screen;
        self.entries = entries;
        self.rows = rows_of(entries);
        self.selected = selected;
    }

    /// Starts the countdown, if there is anything to start.
    fn wait(&mut self, seconds: u32) -> Effect<'a> {
        if !self.rows.is_empty() {
            self.wait_ms = Some(seconds.saturating_mul(1000));
        }
        Effect::Open(self.screen)
    }

    /// The screen showing.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The lines of the list that shows.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The chosen line.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The line of the top level that opened Troubleshooting.
    #[must_use]
    pub fn parent(&self) -> usize {
        self.parent
    }

    /// The seconds the countdown shows, or none when it is not running.
    #[must_use]
    pub fn seconds_left(&self) -> Option<u32> {
        self.wait_ms.map(seconds_of)
    }

    /// The line under the start-trouble screen's title.
    #[must_use]
    pub fn trouble_line(&self) -> Fixed {
        self.plan.trouble.as_ref().map_or(Fixed::NothingChanged, |trouble| trouble.line)
    }

    /// Whether the countdown ends in the usual start: on the start-trouble
    /// screen with its first choice, Start normally, chosen. With Rescue
    /// chosen after three starts that did not finish, it does not.
    #[must_use]
    pub fn starts_normally(&self) -> bool {
        self.screen == Screen::StartTrouble
            && self.entries.get(self.selected).is_some_and(|entry| entry.id == "trouble-normal")
    }

    /// The note that replaces the hints.
    #[must_use]
    pub fn note(&self) -> Option<Note> {
        self.note
    }

    /// The edit line, on the edit screen.
    #[must_use]
    pub fn edit_line(&self) -> Option<&EditLine> {
        self.line.as_ref().map(|(line, _, _)| line)
    }

    /// The hint under the list of the screen that shows.
    #[must_use]
    pub fn hint(&self) -> Option<Hint> {
        match self.screen {
            Screen::Hidden | Screen::CouldNotStart => None,
            Screen::Menu if self.plan.kind() == crate::plan::Kind::Live => Some(Hint::Stick),
            Screen::Menu => Some(Hint::Menu),
            Screen::Troubleshooting => Some(Hint::Troubleshooting),
            Screen::StartTrouble => Some(Hint::StartTrouble),
            Screen::Edit => Some(Hint::Edit),
        }
    }

    /// Holds a running countdown until [`Menu::announced`], at no less than
    /// [`SPOKEN_WAIT_SECONDS`]. True when it changed what the countdown
    /// shows.
    fn hold(&mut self) -> bool {
        let Some(was) = self.wait_ms else { return false };
        self.held = true;
        let now = was.max(SPOKEN_WAIT_SECONDS * 1000);
        self.wait_ms = Some(now);
        seconds_of(now) != seconds_of(was)
    }

    /// Speech was turned on or off. Turned on, a running countdown is held
    /// as [`Menu::open_with`] holds it, and a hidden menu shows and waits for a
    /// person, as a key in the hidden second makes it; turned off, the
    /// countdown runs again.
    pub fn set_speech(&mut self, on: bool) -> Effect<'a> {
        if !on {
            self.held = false;
            return Effect::Nothing;
        }
        if self.screen == Screen::Hidden {
            self.wait_ms = None;
            self.screen = Screen::Menu;
            return Effect::Open(Screen::Menu);
        }
        if self.hold() { Effect::Redraw(Redraw::Footer) } else { Effect::Nothing }
    }

    /// The first announcement of the screen has ended: a held countdown
    /// runs.
    pub fn announced(&mut self) {
        self.held = false;
    }

    /// Whether the countdown is held for the first announcement.
    #[must_use]
    pub fn held(&self) -> bool {
        self.held && self.wait_ms.is_some()
    }

    /// Time has passed: `elapsed_ms` since the last call. The countdown
    /// ends in the start of the chosen line, which is the default unless a
    /// key moved it, and a key stops the countdown. A held countdown waits.
    pub fn tick(&mut self, elapsed_ms: u32) -> Effect<'a> {
        if self.held {
            return Effect::Nothing;
        }
        let Some(was) = self.wait_ms else { return Effect::Nothing };
        let left = was.saturating_sub(elapsed_ms);
        if left == 0 {
            self.wait_ms = None;
            return self.start_selected();
        }
        self.wait_ms = Some(left);
        if seconds_of(left) != seconds_of(was) && self.screen != Screen::Hidden {
            Effect::Redraw(Redraw::Footer)
        } else {
            Effect::Nothing
        }
    }

    /// A key was pressed.
    pub fn key(&mut self, key: Key) -> Effect<'a> {
        if key == Key::Speech {
            return Effect::Speech;
        }
        match self.screen {
            Screen::Hidden => self.hidden_key(key),
            // Shift is a key only in the hidden second: one still held as
            // the menu shows does not stop its countdown.
            _ if key == Key::ShiftHeld => Effect::Nothing,
            Screen::Edit => self.edit_key(key),
            _ => {
                let was_counting = self.wait_ms.take().is_some();
                let had_note = self.note.take().is_some();
                let effect = self.list_key(key);
                match effect {
                    Effect::Nothing if was_counting || had_note => Effect::Redraw(Redraw::Footer),
                    Effect::Redraw(Redraw::Rows { .. }) if was_counting || had_note => {
                        Effect::Redraw(Redraw::All)
                    }
                    other => other,
                }
            }
        }
    }

    /// Esc, F4 or Shift in the hidden second shows the menu, and it waits
    /// for a person: GRUB's hidden menu cancels its timeout the same way.
    fn hidden_key(&mut self, key: Key) -> Effect<'a> {
        if !matches!(key, Key::Esc | Key::F4 | Key::ShiftHeld) {
            return Effect::Nothing;
        }
        self.wait_ms = None;
        self.screen = Screen::Menu;
        Effect::Open(Screen::Menu)
    }

    fn list_key(&mut self, key: Key) -> Effect<'a> {
        let count = self.rows.len();
        if count == 0 {
            return Effect::Nothing;
        }
        match key {
            Key::Up => self.choose((self.selected + count - 1) % count),
            Key::Down => self.choose((self.selected + 1) % count),
            Key::Home => self.choose(0),
            Key::End => self.choose(count - 1),
            Key::Enter => self.activate(self.selected),
            Key::Right if self.rows[self.selected].opens_list => self.activate(self.selected),
            Key::Left | Key::Esc if self.screen == Screen::Troubleshooting => self.close_list(),
            Key::Char(c) => self.char_key(c),
            _ => Effect::Nothing,
        }
    }

    fn char_key(&mut self, c: char) -> Effect<'a> {
        if let Some(digit) = c.to_digit(10).filter(|&digit| digit != 0) {
            let index = digit as usize - 1;
            return if index < self.rows.len() { self.activate(index) } else { Effect::Nothing };
        }
        if c.eq_ignore_ascii_case(&'e') {
            return self.open_edit();
        }
        let hotkey = self
            .rows
            .iter()
            .position(|row| row.hotkey.is_some_and(|key| key.eq_ignore_ascii_case(&c)));
        hotkey.map_or(Effect::Nothing, |index| self.activate(index))
    }

    fn choose(&mut self, now: usize) -> Effect<'a> {
        let was = mem::replace(&mut self.selected, now);
        if was == now { Effect::Nothing } else { Effect::Redraw(Redraw::Rows { was, now }) }
    }

    /// Chooses row `index` and does what it does.
    fn activate(&mut self, index: usize) -> Effect<'a> {
        self.selected = index;
        if self.screen == Screen::CouldNotStart {
            return if index == 0 { Effect::Start(Chosen::Next) } else { self.show_menu() };
        }
        let entries = self.entries;
        match &entries[index].item {
            Item::Start(_) => Effect::Start(Chosen::Entry(&entries[index])),
            Item::Submenu(list) => {
                self.parent = index;
                self.go(Screen::Troubleshooting, list, 0);
                Effect::Open(Screen::Troubleshooting)
            }
            Item::MoreChoices => self.show_menu(),
        }
    }

    /// The whole menu, with its default chosen and no countdown.
    fn show_menu(&mut self) -> Effect<'a> {
        let plan = self.plan;
        self.go(Screen::Menu, &plan.entries, plan.default);
        Effect::Open(Screen::Menu)
    }

    fn close_list(&mut self) -> Effect<'a> {
        let (plan, parent) = (self.plan, self.parent);
        self.go(Screen::Menu, &plan.entries, parent);
        Effect::Open(Screen::Menu)
    }

    /// Starts the chosen line, as the end of a countdown does.
    fn start_selected(&mut self) -> Effect<'a> {
        if self.screen == Screen::CouldNotStart {
            return Effect::Start(Chosen::Next);
        }
        match self.entries.get(self.selected) {
            Some(entry) if matches!(entry.item, Item::Start(_)) => {
                Effect::Start(Chosen::Entry(entry))
            }
            _ => Effect::Open(self.screen),
        }
    }

    fn open_edit(&mut self) -> Effect<'a> {
        if !matches!(self.screen, Screen::Menu | Screen::Troubleshooting) {
            return Effect::Nothing;
        }
        let entry = &self.entries[self.selected];
        let Item::Start(action) = &entry.item else { return Effect::Nothing };
        match self.plan.edit(action) {
            Ok(edit) => {
                self.line = Some((EditLine::new(&edit), entry, self.screen));
                self.screen = Screen::Edit;
                Effect::Open(Screen::Edit)
            }
            Err(EditRefused::SecureBoot) => {
                self.note = Some(Note::SecureBoot);
                Effect::Redraw(Redraw::Footer)
            }
            Err(EditRefused::NotEditable) => Effect::Nothing,
        }
    }

    fn edit_key(&mut self, key: Key) -> Effect<'a> {
        let Some((line, entry, back)) = &mut self.line else { return Effect::Nothing };
        let changed = match key {
            Key::Enter => return Effect::Start(Chosen::Edited(entry, line.edit())),
            Key::Esc => {
                let back = *back;
                self.line = None;
                self.screen = back;
                return Effect::Open(back);
            }
            Key::Left => line.left(),
            Key::Right => line.right(),
            Key::Home => line.home(),
            Key::End => line.end(),
            Key::Backspace => line.backspace(),
            Key::Delete => line.delete(),
            Key::Char(c) => line.insert(c),
            Key::Up | Key::Down | Key::F4 | Key::ShiftHeld | Key::Speech => Changed::No,
        };
        if changed == Changed::No { Effect::Nothing } else { Effect::Redraw(Redraw::Line) }
    }
}
