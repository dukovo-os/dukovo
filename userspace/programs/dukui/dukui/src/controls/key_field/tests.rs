// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A key's field as a person uses it: the keyboard, the pointer, its menu,
//! the screen reader and what it refuses, through `TestApp`.

use std::cell::RefCell;

use super::key_field;
use crate::access::{Action, Role};
use crate::controls::golden::sheets_after;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::testing::{KeyboardLayout, TestApp};
use crate::widget::{Event, KeyCode};
use crate::{Attributes, CommandState, Commands, Component, Cx, SetsValue, Text, button, col, row};

thread_local! {
    /// The keys the fields sent, and whether the save shortcut ran.
    static SENT: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
}

fn sent() -> Vec<Cmd> {
    SENT.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Zap(Option<KeyCode>),
    Locked(Option<KeyCode>),
    Save,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Zap(_) => "keys.zap",
            Cmd::Locked(_) => "keys.locked",
            Cmd::Save => "keys.save",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Save => Attributes::new().shortcuts(&["Ctrl+S", "s"]),
            Cmd::Zap(_) => Attributes::new(),
            // As an app's is, since a key has no form that a client could send.
            Cmd::Locked(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::Zap(_) => "Zap",
            Cmd::Locked(_) => "Locked",
            Cmd::Save => "Save",
        }))
    }
}

impl SetsValue<Option<KeyCode>> for Cmd {
    fn with_value(self, key: Option<KeyCode>) -> Cmd {
        match self {
            Cmd::Zap(_) => Cmd::Zap(key),
            Cmd::Locked(_) => Cmd::Locked(key),
            Cmd::Save => panic!("Save has no value field"),
        }
    }
}

/// One field with a first key, whose K another action has, one that cannot
/// be set and a button whose shortcuts must not run while a field waits.
struct Page {
    zap: Option<KeyCode>,
}

impl Default for Page {
    fn default() -> Page {
        Page { zap: Some(KeyCode::KeyX) }
    }
}

impl Component for Page {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![
            key_field(self.zap, Cmd::Zap)
                .first(Some(KeyCode::KeyX))
                .used_by(|key| (key == KeyCode::KeyK).then(|| Text::verbatim("Fire"))),
            key_field(None, Cmd::Locked),
            button(Cmd::Save),
        ]
        .into_element()
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        match command {
            Cmd::Locked(_) => CommandState::unavailable(Text::verbatim("A game is running.")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Page>) {
        if let Cmd::Zap(key) = command {
            self.zap = key;
        }
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

/// What the field named `name` shows.
fn shows(app: &mut TestApp, name: &str) -> String {
    app.find(Role::Button, name).value()
}

/// The app with the Zap field waiting for a key.
fn waiting() -> TestApp {
    let mut app = TestApp::showing(Page::default());
    app.click(Role::Button, "Zap");
    assert!(app.holds_keys());
    app
}

#[test]
fn a_press_has_it_wait_and_the_next_key_is_sent_by_its_place() {
    let mut app = TestApp::showing(Page::default());
    assert_eq!(shows(&mut app, "Zap"), "X");
    app.click(Role::Button, "Zap");
    app.press("j");
    assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::KeyJ))]);
    assert_eq!(shows(&mut app, "Zap"), "J");
    assert!(!app.holds_keys());
}

#[test]
fn enter_and_space_have_it_wait_and_a_modifier_is_a_key_like_any_other() {
    for start in ["Enter", "Space"] {
        let mut app = TestApp::showing(Page::default());
        app.press("Tab");
        app.press("Shift+Tab");
        app.press(start);
        assert!(app.holds_keys(), "{start}");
        app.tap_alt();
        assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::AltLeft))], "{start}");
        assert_eq!(shows(&mut app, "Zap"), "Left Alt");
    }
}

#[test]
fn no_shortcut_of_the_window_runs_while_it_waits() {
    let mut app = waiting();
    app.press("s");
    assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::KeyS))]);
    app.press("Ctrl+S");
    assert_eq!(sent(), [Cmd::Save]);
}

#[test]
fn escape_another_press_and_the_focus_going_leave_the_key_as_it_was() {
    let mut app = waiting();
    app.press("Escape");
    assert!(!app.holds_keys());
    app.click(Role::Button, "Zap");
    app.click(Role::Button, "Zap");
    assert!(!app.holds_keys());
    app.click(Role::Button, "Zap");
    app.click(Role::Button, "Save");
    assert!(!app.holds_keys());
    assert_eq!(sent(), [Cmd::Save]);
    assert_eq!(shows(&mut app, "Zap"), "X");
}

#[test]
fn delete_and_backspace_empty_a_field_that_waits_for_nothing() {
    for key in ["Delete", "Backspace"] {
        let mut app = TestApp::showing(Page::default());
        app.press("Tab");
        app.press("Shift+Tab");
        app.press(key);
        assert_eq!(sent(), [Cmd::Zap(None)], "{key}");
        assert_eq!(shows(&mut app, "Zap"), "None");
        app.press(key);
        assert!(sent().is_empty(), "an empty field has nothing to take away");
    }
}

#[test]
fn a_system_key_is_refused_with_its_reason_and_it_goes_on_waiting() {
    let mut app = waiting();
    app.press("F11");
    assert!(app.holds_keys());
    assert!(sent().is_empty());
    let said: Vec<String> = app.announcements().iter().map(|said| said.text.clone()).collect();
    assert_eq!(said.last().map(String::as_str), Some("F11 makes the window full screen."));
    app.press("j");
    assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::KeyJ))]);
}

#[test]
fn a_key_of_another_action_is_taken_once_it_is_pressed_again() {
    let mut app = waiting();
    app.press("k");
    assert!(app.holds_keys() && sent().is_empty());
    let asks = "K is used for Fire. Press it again to use it here.";
    let plain = |text: &str| text.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(plain(&app.find(Role::Button, "Zap").description()), asks);
    assert_eq!(app.surfaces().len(), 1);
    app.press("k");
    assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::KeyK))]);
    assert!(app.surfaces().is_empty());
    drop(app);
    // The person keeps it there by another key, and by Escape.
    for (then, sends) in [("j", vec![Cmd::Zap(Some(KeyCode::KeyJ))]), ("Escape", Vec::new())] {
        let mut app = waiting();
        app.press("k");
        app.press(then);
        assert_eq!(sent(), sends);
        assert!(!app.holds_keys() && app.surfaces().is_empty());
    }
}

#[test]
fn the_key_that_had_it_wait_can_be_the_key() {
    let mut app = TestApp::showing(Page::default());
    app.press("Tab");
    app.press("Shift+Tab");
    app.press("Space");
    app.press("Space");
    assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::Space))]);
    assert!(!app.holds_keys());
}

#[test]
fn golden_images_of_a_field_that_asks_about_a_key() {
    let mut app = waiting();
    app.resize(280, 120);
    app.press("k");
    app.snapshot_in("key_field_asks", crate::testing::Variants::ALL);
}

#[test]
fn its_menu_brings_the_first_key_back_and_takes_the_key_away() {
    let mut app = TestApp::showing(Page::default());
    app.right_click(Role::Button, "Zap");
    app.click(Role::MenuItem, "No key");
    assert_eq!(sent(), [Cmd::Zap(None)]);
    app.right_click(Role::Button, "Zap");
    app.click(Role::MenuItem, "First key back");
    assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::KeyX))]);
}

#[test]
fn the_reader_has_its_name_value_and_what_to_do_and_can_start_it() {
    let mut app = TestApp::showing(Page::default());
    let field = app.find(Role::Button, "Zap");
    assert_eq!(field.value(), "X");
    app.find(Role::Button, "Zap").perform(Action::Default);
    assert!(app.holds_keys());
    let said: Vec<String> = app.announcements().iter().map(|said| said.text.clone()).collect();
    assert_eq!(said, ["Press a key. Escape leaves it as it was."]);
    assert_eq!(
        app.find(Role::Button, "Zap").description(),
        "Press a key. Escape leaves it as it was."
    );
    app.check_accessibility();
}

#[test]
fn a_field_whose_command_cannot_run_waits_for_nothing_and_says_why() {
    let mut app = TestApp::showing(Page::default());
    assert_eq!(app.find(Role::Button, "Locked").reason(), "A game is running.");
    app.click(Role::Button, "Locked");
    assert!(!app.holds_keys());
}

#[test]
fn it_shows_the_key_as_the_persons_layout_prints_it() {
    let mut app = TestApp::showing(Page::default());
    app.set_layout(KeyboardLayout::German);
    app.click(Role::Button, "Zap");
    app.press("z");
    assert_eq!(sent(), [Cmd::Zap(Some(KeyCode::KeyY))]);
    assert_eq!(shows(&mut app, "Zap"), "Z");
    app.set_layout(KeyboardLayout::Us);
    assert_eq!(shows(&mut app, "Zap"), "Y");
}

/// The fields of the sheet, whose "editor.locked" the sheet's tree cannot
/// run.
#[derive(Clone, Debug, PartialEq)]
enum Drawn {
    Key(Option<KeyCode>),
    Locked(Option<KeyCode>),
}

impl Commands for Drawn {
    fn id(&self) -> &'static str {
        match self {
            Drawn::Key(_) => "editor.key",
            Drawn::Locked(_) => "editor.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Zap"))
    }
}

impl SetsValue<Option<KeyCode>> for Drawn {
    fn with_value(self, key: Option<KeyCode>) -> Drawn {
        match self {
            Drawn::Key(_) => Drawn::Key(key),
            Drawn::Locked(_) => Drawn::Locked(key),
        }
    }
}

#[test]
fn key_fields_in_their_variants() {
    let field = |key| key_field(Some(key), Drawn::Key);
    let view: Element<Drawn> = col![
        row![field(KeyCode::ArrowLeft), field(KeyCode::ArrowRight)].spacing(9.0),
        row![field(KeyCode::ArrowUp), field(KeyCode::ArrowDown)].spacing(9.0),
        row![field(KeyCode::Space), field(KeyCode::KeyQ)].spacing(9.0),
        row![field(KeyCode::NumpadEnter), key_field(None, Drawn::Key)].spacing(9.0),
        row![key_field(None, Drawn::Key), key_field(Some(KeyCode::KeyP), Drawn::Locked)]
            .spacing(9.0),
    ]
    .padding(8.0)
    .spacing(6.0);
    // The first of the last row waits for a key.
    sheets_after("key_field", Size::new(234.0, 170.0), &view, &|window| {
        window.deliver(&[vec![4, 0, 0]], &Event::Action(Action::Default));
        window.layout(Size::new(234.0, 170.0));
    });
}
