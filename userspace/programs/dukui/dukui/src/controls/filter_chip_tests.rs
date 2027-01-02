// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chips of a search: pointer, keys, reader, the next line in a narrow
//! window, what cannot run, and their picture.

use super::golden::sheets;
use super::tests::{Cmd, E};
use crate::access::{Action, Role};
use crate::layout::Size;
use crate::testing::TestApp;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, SearchQuery, Text,
    col, filter_chip, text, wrap,
};

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Search(String),
    Only(bool),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Search(_) => "find.search",
            Act::Only(_) => "find.only",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

struct Find {
    text: String,
    only: bool,
    locked: bool,
}

impl Component for Find {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let query = SearchQuery::read(&self.text, &["by", "in"]);
        let chips = query.parts().iter().enumerate().map(|(index, part)| {
            let words = Text::from(query.text()[part.range()].to_owned());
            filter_chip(words, true, Act::Search(query.without(index))).removable().key(index)
        });
        let only = filter_chip(Text::verbatim("Only mine"), self.only, Act::Only(!self.only));
        col![text(Text::from(format!("[{}]", self.text))), wrap(chips), only]
    }

    fn command_state(&self, command: &Act) -> CommandState {
        match command {
            Act::Search(_) if self.locked => {
                CommandState::unavailable(Text::verbatim("The search runs"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<Find>) {
        match command {
            Act::Search(text) => self.text = text,
            Act::Only(only) => self.only = only,
        }
    }
}

fn find(locked: bool) -> TestApp {
    let mut app =
        TestApp::showing(Find { text: "harbor by:kofi in:src".into(), only: false, locked });
    app.resize(400, 200);
    app
}

fn shows(app: &mut TestApp, text: &str) -> bool {
    app.has(Role::Label, &format!("[{text}]"))
}

#[test]
fn a_press_on_a_removable_chip_takes_its_part_out_of_the_text() {
    let mut app = find(false);
    app.click(Role::Button, "by:kofi");
    assert!(shows(&mut app, "harbor in:src"));
}

#[test]
fn delete_and_backspace_take_a_chip_away_and_space_turns_one_on() {
    let mut app = find(false);
    app.find(Role::Button, "harbor").perform(Action::Focus);
    app.press("Delete");
    assert!(shows(&mut app, "by:kofi in:src"));
    // The keyboard is on the chip that took its place.
    app.press("Backspace");
    assert!(shows(&mut app, "in:src"));
    app.find(Role::ToggleButton, "Only mine").perform(Action::Focus);
    app.press("Delete");
    assert!(!app.find(Role::ToggleButton, "Only mine").is_checked());
    app.press("Space");
    assert!(app.find(Role::ToggleButton, "Only mine").is_checked());
}

#[test]
fn a_key_held_down_takes_one_chip_away() {
    let mut app = find(false);
    app.find(Role::Button, "harbor").perform(Action::Focus);
    app.hold("Delete", 5);
    assert!(shows(&mut app, "by:kofi in:src"));
}

#[test]
fn the_reader_hears_remove_and_can_do_it() {
    let mut app = find(false);
    assert_eq!(app.find(Role::Button, "in:src").description(), "Remove");
    app.find(Role::Button, "in:src").perform(Action::Default);
    assert!(shows(&mut app, "harbor by:kofi"));
}

#[test]
fn a_chip_that_cannot_run_takes_no_press_and_says_why() {
    let mut app = find(true);
    assert!(!app.find(Role::Button, "in:src").is_enabled());
    assert_eq!(app.find(Role::Button, "in:src").reason(), "The search runs");
    let [x, y, width, height] = app.find(Role::Button, "in:src").place().expect("shows");
    let at = (f64::from(x) + f64::from(width) / 2.0, f64::from(y) + f64::from(height) / 2.0);
    app.press_at(at);
    app.release_at(at);
    assert!(shows(&mut app, "harbor by:kofi in:src"));
}

#[test]
fn chips_go_to_the_next_line_in_a_narrow_window() {
    let mut app = find(false);
    let top = |app: &mut TestApp, name| app.find(Role::Button, name).place().expect("shows")[1];
    assert_eq!(top(&mut app, "harbor"), top(&mut app, "in:src"));
    app.resize(120, 200);
    assert!(top(&mut app, "in:src") > top(&mut app, "harbor"));
}

#[test]
fn filter_chips_in_their_variants() {
    let chip = |words: &'static str, on| filter_chip(Text::verbatim(words), on, Cmd::Save);
    let view: E = col![
        chip("This folder", true),
        chip("Everywhere", false),
        chip("by Kofi Mensah", true).removable(),
        chip("Changed", false).menu(false),
        filter_chip(Text::verbatim("Locked"), true, Cmd::Locked(false)).removable(),
    ]
    .padding(8.0)
    .spacing(6.0)
    .align(crate::layout::Align::Start);
    sheets("filter-chip", Size::new(180.0, 190.0), &view);
}
