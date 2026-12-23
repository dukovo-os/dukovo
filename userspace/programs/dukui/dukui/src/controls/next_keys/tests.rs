// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `next_keys` driven as a person drives it: what the waiting takes, what
//! goes on as before without it, and each way it ends.

use super::next_keys;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::widget::KeyEvent;
use crate::{Attributes, Commands, Component, Cx, Text, button, col, text};

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Wait(bool),
    Took(String),
    Save,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Wait(_) => "test.wait",
            Cmd::Took(_) => "test.took",
            Cmd::Save => "test.save",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Save => Attributes::new().shortcuts(&["Ctrl+S", "Escape"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Save"))
    }
}

/// A page with a button that waits, and what became of each key.
#[derive(Default)]
struct Page {
    waits: bool,
    heard: Vec<String>,
}

/// The keys of `event` in words; none for those that hold Alt alone.
fn took(event: &KeyEvent) -> Option<Cmd> {
    let held = event.modifiers();
    let names = [(held.control, "Ctrl"), (held.logo, "Super"), (held.shift, "Shift")];
    let names: Vec<&str> = names.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    (!held.alt).then(|| Cmd::Took(format!("{names:?} {:?} {:?}", event.code(), event.latin())))
}

impl Component for Page {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let words = if self.waits { "Press a key" } else { "Super+D" };
        let waits = next_keys(text(Text::verbatim(words)));
        let waits = waits.on_wait(Cmd::Wait).on_keys(|event| took(&event));
        col![waits, button(Cmd::Save), text(Text::data(&self.heard.join(", ")))].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Page>) {
        match command {
            Cmd::Wait(waits) => self.waits = waits,
            Cmd::Took(keys) => self.heard.push(keys),
            Cmd::Save => self.heard.push("saved".to_owned()),
        }
    }
}

/// The app with the button pressed, so that it waits.
fn waiting() -> TestApp {
    let mut app = TestApp::showing(Page::default());
    app.click(Role::Button, "Super+D");
    app.expect(Role::Button, "Press a key");
    app
}

#[test]
fn a_press_has_it_wait_and_the_next_key_with_what_is_held_is_its_alone() {
    let mut app = waiting();
    assert!(app.holds_keys());
    app.press("Ctrl+S");
    app.expect(Role::Button, "Super+D");
    app.expect(Role::Label, "[\"Ctrl\"] KeyS Some('s')");
    assert!(!app.holds_keys());
    // The next is the app's again.
    app.press("Ctrl+S");
    app.expect(Role::Label, "[\"Ctrl\"] KeyS Some('s'), saved");
}

#[test]
fn escape_alt_and_the_keys_of_the_window_are_the_button_s_too_while_it_waits() {
    for (keys, heard) in [
        ("Escape", "[] Escape None"),
        ("Super+E", "[\"Super\"] KeyE Some('e')"),
        ("Tab", "[] Tab None"),
        ("F10", "[] F10 None"),
        ("Ctrl+Shift+P", "[\"Ctrl\", \"Shift\"] KeyP Some('p')"),
    ] {
        let mut app = waiting();
        app.press(keys);
        app.expect(Role::Label, heard);
        app.expect(Role::Button, "Super+D");
    }
}

#[test]
fn a_modifier_alone_is_waited_with_and_opens_no_menu() {
    let mut app = waiting();
    app.tap_alt();
    app.expect(Role::Button, "Press a key");
    assert!(app.holds_keys());
}

#[test]
fn keys_that_are_nothing_to_the_app_end_the_waiting_all_the_same() {
    let mut app = waiting();
    app.press("Alt+X");
    app.expect(Role::Button, "Super+D");
    assert!(!app.holds_keys());
}

#[test]
fn it_waits_no_longer_once_the_person_works_elsewhere_or_presses_it_again() {
    let mut app = waiting();
    app.click(Role::Button, "Save");
    app.expect(Role::Button, "Super+D");
    app.expect(Role::Label, "saved");
    assert!(!app.holds_keys());
    app.click(Role::Button, "Super+D");
    app.click(Role::Button, "Press a key");
    app.expect(Role::Button, "Super+D");
    assert!(!app.holds_keys());
}

#[test]
fn enter_has_it_wait_and_is_not_the_key_it_waits_for() {
    let mut app = TestApp::showing(Page::default());
    app.press("Enter");
    app.expect(Role::Button, "Press a key");
    app.press("Enter");
    app.expect(Role::Label, "[] Enter None");
}
