// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `disclosure` driven as a person drives it: a header the tests click and
//! press keys at, whose details are made only while it is open, and read
//! back through the screen reader's nodes. The golden images are in
//! `golden`.

use std::cell::Cell;

use super::disclosure;
use crate::access::{Action, Role};
use crate::command::SetsValue;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col, text};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    Open(bool),
    Before,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Open(_) => "about.open",
            Cmd::Before => "about.before",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Before"))
    }
}

impl SetsValue<bool> for Cmd {
    fn with_value(self, value: bool) -> Cmd {
        match self {
            Cmd::Open(_) => Cmd::Open(value),
            other => panic!("{other:?} has no value field"),
        }
    }
}

thread_local! {
    /// How many times the details were made.
    static MADE: Cell<usize> = const { Cell::new(0) };
}

fn made() -> usize {
    MADE.with(Cell::get)
}

struct About {
    open: bool,
    locked: bool,
}

fn details() -> Element<Cmd> {
    MADE.with(|made| made.set(made.get() + 1));
    text(Text::verbatim("Version: 1.4.2")).into_element()
}

impl Component for About {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let title = if self.open { "Hide details" } else { "Show details" };
        col![button(Cmd::Before), disclosure(Text::verbatim(title), self.open, Cmd::Open, details),]
            .into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<About>) {
        if let Cmd::Open(open) = command {
            self.open = open;
        }
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        match command {
            Cmd::Open(_) if self.locked => {
                CommandState::unavailable(Text::verbatim("Details are not available"))
            }
            _ => CommandState::available(),
        }
    }
}

fn app_with(open: bool, locked: bool) -> TestApp {
    MADE.with(|made| made.set(0));
    TestApp::showing(About { open, locked })
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

#[test]
fn closed_details_are_not_made_and_not_read() {
    let mut app = app_with(false, false);
    app.expect(Role::Button, "Show details");
    app.expect_none(Role::Label, "Version: 1.4.2");
    assert_eq!(made(), 0);
}

#[test]
fn a_press_opens_the_details_and_another_closes_them() {
    let mut app = app_with(false, false);
    app.click(Role::Button, "Show details");
    app.expect(Role::Button, "Hide details");
    app.expect(Role::Label, "Version: 1.4.2");
    assert!(made() > 0);
    app.click(Role::Button, "Hide details");
    app.expect_none(Role::Label, "Version: 1.4.2");
}

#[test]
fn space_and_enter_toggle_it_from_the_keyboard() {
    let mut app = app_with(false, false);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Show details"));
    app.press("Space");
    app.expect(Role::Label, "Version: 1.4.2");
    app.press("Enter");
    app.expect_none(Role::Label, "Version: 1.4.2");
}

#[test]
fn the_screen_reader_reads_a_button_that_is_collapsed_or_expanded() {
    let mut app = app_with(false, false);
    assert!(!app.find(Role::Button, "Show details").is_expanded());
    app.find(Role::Button, "Show details").perform(Action::Expand);
    assert!(app.find(Role::Button, "Hide details").is_expanded());
    app.find(Role::Button, "Hide details").perform(Action::Collapse);
    assert!(!app.find(Role::Button, "Show details").is_expanded());
}

#[test]
fn a_disclosure_that_cannot_be_used_says_why_and_takes_no_focus() {
    let mut app = app_with(false, true);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Before"));
    app.click(Role::Button, "Show details");
    app.expect_none(Role::Label, "Version: 1.4.2");
    let header = app.find(Role::Button, "Show details");
    assert!(!header.is_enabled());
    assert_eq!(header.reason(), "Details are not available");
}
