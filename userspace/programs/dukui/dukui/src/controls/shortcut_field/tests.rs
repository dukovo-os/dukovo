// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shortcut field in a window, as a person and the screen reader meet
//! it: listening, the keys it takes and refuses, keys that are in use, and a
//! field that cannot run.

use std::cell::RefCell;

use dukui_text::Weight;

use super::{Shortcut, Taken, WIDTH, shortcut_field, strong};
use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::layout::Size;
use crate::testing::{Announcement, Direction, TestApp};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, SetsValue, Text,
    button, col,
};

thread_local! {
    static RAN: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Command> {
    RAN.with_borrow_mut(std::mem::take)
}

fn keys(written: &str) -> Shortcut {
    written.parse().expect("a shortcut")
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Open(Option<Shortcut>),
    Locked(Option<Shortcut>),
    Take(Shortcut),
    Save,
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::Open(_) => "test.open",
            Command::Locked(_) => "test.locked",
            Command::Take(_) => "test.take",
            Command::Save => "test.save",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Command::Save => Attributes::new().shortcuts(&["Ctrl+S", "Escape"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Command::Open(_) => "Drop-down",
            Command::Locked(_) => "Locked",
            Command::Take(_) => "Take",
            Command::Save => "Save",
        }))
    }
}

impl SetsValue<Option<Shortcut>> for Command {
    fn with_value(self, value: Option<Shortcut>) -> Command {
        match self {
            Command::Open(_) => Command::Open(value),
            Command::Locked(_) => Command::Locked(value),
            other => other,
        }
    }
}

struct Page {
    open: Option<Shortcut>,
    /// The keys of Search.
    search: Option<Shortcut>,
    /// What Search is called.
    name: &'static str,
}

impl Default for Page {
    fn default() -> Page {
        Page { open: Some(keys("Super+`")), search: Some(keys("Super+S")), name: "Search" }
    }
}

impl Component for Page {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        let (search, name) = (self.search, self.name);
        let taken = move |pressed: &Shortcut| {
            (Some(*pressed) == search)
                .then(|| Taken { name: Text::verbatim(name), take: Some(Command::Take(*pressed)) })
        };
        col![
            shortcut_field(self.open, Command::Open).taken_by(taken),
            shortcut_field(None, Command::Locked),
            button(Command::Save),
        ]
        .into_element()
    }

    fn run(&mut self, command: Command, _cx: &mut Cx<Page>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Command::Open(open) => self.open = open,
            Command::Take(taken) => {
                self.search = None;
                self.open = Some(taken);
            }
            Command::Locked(_) | Command::Save => {}
        }
    }

    fn command_state(&self, command: &Command) -> CommandState {
        match command {
            Command::Locked(_) => CommandState::unavailable(Text::verbatim("Set by your school")),
            _ => CommandState::available(),
        }
    }
}

fn app() -> TestApp {
    ran();
    TestApp::showing(Page::default())
}

fn listening() -> TestApp {
    let mut app = app();
    app.click(Role::Button, "Drop-down");
    assert!(app.holds_keys());
    app
}

fn value(app: &mut TestApp) -> String {
    app.find(Role::Button, "Drop-down").value()
}

#[test]
fn a_press_has_it_listen_and_the_next_chord_is_sent() {
    let mut app = app();
    assert_eq!(value(&mut app), "Super+`");
    app.click(Role::Button, "Drop-down");
    let heard = app.announcements();
    assert!(heard.iter().any(|said: &Announcement| format!("{said:?}").contains("Listening")));
    app.press("Ctrl+S");
    // The window's own Ctrl+S did not run.
    assert_eq!(ran(), [Command::Open(Some(keys("Ctrl+S")))]);
    assert!(!app.holds_keys());
    assert_eq!(value(&mut app), "Control+S");
}

#[test]
fn enter_and_space_start_it_and_tab_and_keys_of_the_window_are_taken() {
    for (start, chord) in [("Enter", "Tab"), ("Space", "Alt+F4"), ("Enter", "Super+Space")] {
        let mut app = app();
        app.press(start);
        assert!(app.holds_keys(), "{start}");
        app.press(chord);
        assert_eq!(ran(), [Command::Open(Some(keys(chord)))], "{chord}");
    }
}

#[test]
fn escape_alone_keeps_the_keys_and_backspace_alone_removes_them() {
    let mut app = listening();
    app.press("Escape");
    assert_eq!(ran(), []);
    assert!(!app.holds_keys());
    app.click(Role::Button, "Drop-down");
    app.press("Backspace");
    assert_eq!(ran(), [Command::Open(None)]);
    assert_eq!(value(&mut app), "None");
}

#[test]
fn a_key_that_types_is_refused_with_the_reason() {
    for chord in ["a", "Shift+A", "Space"] {
        let mut app = listening();
        app.press(chord);
        assert_eq!(ran(), [], "{chord}");
        assert!(!app.holds_keys());
        let field = app.find(Role::Button, "Drop-down");
        assert!(field.description().contains("needs Ctrl, Alt or Super"), "{chord}");
    }
}

/// The tests' fonts have no bold face, so no picture shows it.
#[test]
fn the_keys_stand_out_in_the_sentence_that_says_who_has_them() {
    for words in ["Super+S is taken by “Search”.", "“Search” hat Super+S."] {
        let (range, weight) = strong(words, keys("Super+S")).expect("the keys are in it");
        assert_eq!((&words[range], weight), ("Super+S", Weight::Bold));
    }
}

#[test]
fn keys_in_use_are_named_and_taken_only_by_the_link() {
    let mut app = listening();
    app.press("Super+S");
    assert_eq!(ran(), []);
    let field = app.find(Role::Button, "Drop-down");
    assert!(field.description().contains("Super+S is taken by"));
    assert_eq!(value(&mut app), "Super+`");
    app.click(Role::Link, "Take it from there");
    assert_eq!(ran(), [Command::Take(keys("Super+S"))]);
    assert_eq!(value(&mut app), "Super+S");
    app.expect_none(Role::Link, "Take it from there");
}

#[test]
fn the_link_is_reached_by_tab_and_by_the_reader() {
    let mut app = listening();
    app.press("Super+S");
    app.press("Tab");
    app.press("Enter");
    assert_eq!(ran(), [Command::Take(keys("Super+S"))]);
    drop(app);

    let mut app = listening();
    app.press("Super+S");
    app.find(Role::Link, "Take it from there").perform(Action::Default);
    app.settle();
    assert_eq!(ran(), [Command::Take(keys("Super+S"))]);
}

#[test]
fn tab_tells_the_reader_whether_the_keys_are_on_the_link_or_on_the_box() {
    let mut app = listening();
    app.press("Super+S");
    let before = app.announcements().len();
    app.press("Tab");
    app.press("Shift+Tab");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said[before..], ["Take it from there", "Super+`"]);
    app.press("Enter");
    assert!(app.holds_keys(), "Enter is the box's again");
}

/// The sentence under the box is wider than the box, which then stands at
/// the end of the field's room in a window that reads from the right.
#[test]
fn the_box_is_pressed_where_it_shows_in_a_window_that_reads_from_the_right() {
    ran();
    let mut app = TestApp::showing(Page {
        name: "Search on this computer and everywhere else",
        ..Page::default()
    });
    app.set_direction(Direction::RightToLeft);
    app.click(Role::Button, "Drop-down");
    app.press("Super+S");
    let [left, top, width, _] = app.find(Role::Button, "Drop-down").place().expect("a place");
    let (left, right, y) = (f64::from(left), f64::from(left + width), f64::from(top) + 8.0);
    assert!(right - left > WIDTH + 20.0, "the sentence is wider than the box");
    app.press_at((left + 5.0, y));
    app.release_at((left + 5.0, y));
    assert!(!app.holds_keys(), "the box does not reach there");
    app.press_at((right - 5.0, y));
    app.release_at((right - 5.0, y));
    assert!(app.holds_keys());
}

#[test]
fn the_reason_for_refused_keys_goes_once_the_field_has_others() {
    let mut app = listening();
    app.press("a");
    app.run(Command::Take(keys("Super+T")));
    let field = app.find(Role::Button, "Drop-down");
    assert_eq!((field.value(), field.description()), ("Super+T".to_owned(), String::new()));
}

#[test]
fn it_listens_no_longer_once_the_person_works_elsewhere_or_presses_it_again() {
    let mut app = listening();
    app.click(Role::Button, "Save");
    assert!(!app.holds_keys());
    assert_eq!(ran(), [Command::Save]);
    app.click(Role::Button, "Drop-down");
    app.click(Role::Button, "Drop-down");
    assert!(!app.holds_keys());
    assert_eq!(ran(), []);
}

#[test]
fn a_field_that_cannot_run_takes_no_focus_and_says_why() {
    let mut app = app();
    let field = app.find(Role::Button, "Locked");
    assert!(!field.is_enabled());
    assert_eq!(field.reason(), "Set by your school");
    app.click(Role::Button, "Locked");
    assert!(!app.holds_keys());
    assert_eq!(ran(), []);
}

#[test]
fn the_sheet_shows_keys_none_and_a_field_that_cannot_run() {
    let view: Element<Command> = col![
        shortcut_field(Some(keys("Super+`")), Command::Open),
        shortcut_field(Some(keys("Ctrl+Shift+S")), Command::Open),
        shortcut_field(None, Command::Open),
    ]
    .into_element();
    sheets("shortcut_fields", Size::new(230.0, 120.0), &view);
}

#[test]
fn a_field_that_listens_and_one_whose_keys_are_in_use_look_as_drawn() {
    let mut app = listening();
    app.snapshot("shortcut_listening");
    app.press("Super+S");
    app.snapshot("shortcut_taken");
}
