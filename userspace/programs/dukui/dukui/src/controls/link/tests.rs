// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `link` worked as a person works it: a page with a link to help and one
//! to each of two lines of code.

use std::cell::RefCell;

use super::super::text;
use super::link;
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::layout::Align;
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, TextStyle, col, row};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmd {
    Help,
    Line(u32),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Help => "page.help",
            Cmd::Line(_) => "page.line",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::Help => "More about notes",
            Cmd::Line(_) => "Go to the line",
        }))
    }
}

thread_local! {
    /// The commands the window ran, in order.
    static RAN: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
}

struct Page {
    lines: [u32; 2],
    has_help: bool,
}

impl Component for Page {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let [first, second] = self.lines.map(|line| {
            let words = Text::data(&format!("notes.rs:{line}"));
            link(Cmd::Line(line)).words(words)
        });
        col![link(Cmd::Help), first, second].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Page>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
        self.lines = self.lines.map(|line| line + 1);
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        if *command == Cmd::Help && !self.has_help {
            return CommandState::unavailable(Text::verbatim("There is no network"));
        }
        CommandState::available()
    }
}

fn page(has_help: bool) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    TestApp::showing(Page { lines: [7, 30], has_help })
}

fn ran() -> Vec<Cmd> {
    RAN.with_borrow_mut(std::mem::take)
}

#[test]
fn a_link_has_the_words_it_shows_for_its_name() {
    let mut app = page(true);
    app.expect(Role::Link, "More about notes");
    app.expect(Role::Link, "notes.rs:7");
    app.expect(Role::Link, "notes.rs:30");
    app.expect_none(Role::Link, "Go to the line");
}

/// The words of a link in a line with others stand on their line.
#[test]
fn a_link_stands_on_the_line_of_the_words_beside_it() {
    let mut app = TestApp::showing(Heading);
    let [title, link] = [(Role::Label, "Title"), (Role::Link, "More about notes")]
        .map(|(role, name)| app.find(role, name).place().expect("it shows"));
    assert!(link[1] > title[1], "the smaller words begin lower: {title:?}, {link:?}");
    assert!(link[1] + link[3] < title[1] + title[3], "and end higher");
}

/// A line of a large word and a link.
struct Heading;

impl Component for Heading {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let title = text(Text::verbatim("Title")).style(TextStyle::display());
        row![title, link(Cmd::Help)].align(Align::Baseline)
    }

    fn run(&mut self, _command: Cmd, _cx: &mut Cx<Heading>) {}
}

/// A caption with a small link at its end is no higher than without it.
#[test]
fn a_small_link_is_as_high_as_the_caption_it_ends_and_is_pressed_as_any() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Caption);
    let [caption, link] = [(Role::Label, "Three are new."), (Role::Link, "More about notes")]
        .map(|(role, name)| app.find(role, name).place().expect("it shows"));
    assert_eq!((caption[1], caption[3]), (link[1], link[3]), "{caption:?}, {link:?}");
    app.click(Role::Link, "More about notes");
    assert_eq!(ran(), [Cmd::Help]);
}

/// A caption that ends with a link.
struct Caption;

impl Component for Caption {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let caption = text(Text::verbatim("Three are new.")).caption();
        row![caption, link(Cmd::Help).caption()].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Caption>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

#[test]
fn a_press_enter_and_the_screen_reader_follow_a_link() {
    let mut app = page(true);
    app.click(Role::Link, "notes.rs:30");
    assert_eq!(ran(), [Cmd::Line(30)]);
    // Its words follow what the page says next.
    app.find(Role::Link, "notes.rs:31").perform(Action::Default);
    assert_eq!(ran(), [Cmd::Line(31)]);
    app.press("Shift+Tab");
    app.press("Enter");
    assert_eq!(ran(), [Cmd::Line(9)]);
}

#[test]
fn a_link_that_leads_nowhere_now_is_passed_by_and_says_why() {
    let mut app = page(false);
    app.click(Role::Link, "More about notes");
    assert!(ran().is_empty());
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("notes.rs:7"));
    assert_eq!(app.find(Role::Link, "More about notes").reason(), "There is no network");
}
