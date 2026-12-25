// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu with a row of icons at its top, as a file's has: how the keyboard
//! goes along it, and what its tips say.

use std::cell::RefCell;
use std::time::Duration;

use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col, menu};

#[derive(Clone, Debug, PartialEq)]
enum Do {
    File,
    Cut,
    Copy,
    Trash,
    Open,
    Look(bool),
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::File => "test.file",
            Do::Cut => "test.cut",
            Do::Copy => "test.copy",
            Do::Trash => "test.trash",
            Do::Open => "test.open",
            Do::Look(_) => "test.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Do::Cut => Attributes::new().icon("edit-cut").shortcuts(&["Ctrl+X"]),
            Do::Copy => Attributes::new().icon("edit-copy"),
            Do::Trash => Attributes::new().icon("user-trash"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Do::File => "notes.txt",
            Do::Cut => "Cut",
            Do::Copy => "Copy",
            Do::Trash => "Move to Trash",
            Do::Open => "Open",
            Do::Look(true) => "Large icons",
            Do::Look(false) => "Small icons",
        }))
    }
}

/// One file, in the middle of its window.
struct Files;

thread_local! {
    /// The commands the window ran, in order.
    static RAN: RefCell<Vec<Do>> = const { RefCell::new(Vec::new()) };
}

impl Component for Files {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let menu = crate::context_menu![
            menu::icon_row([Do::Cut, Do::Trash, Do::Copy]),
            menu::item(Do::Open),
            menu::submenu_of(Text::verbatim("View"), |look| {
                look.push(menu::radio_item(true, Do::Look(true)));
                look.push(menu::radio_item(false, Do::Look(false)));
            })
            .icon("view-grid"),
        ];
        col![button(Do::File).context_menu(menu)].padding(200.0).into_element()
    }

    fn run(&mut self, command: Do, _cx: &mut Cx<Files>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }

    fn command_state(&self, command: &Do) -> CommandState {
        match command {
            Do::Trash => CommandState::unavailable(Text::verbatim("It belongs to the system")),
            _ => CommandState::available(),
        }
    }
}

/// The window with the menu open.
fn open() -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Files);
    app.right_click(Role::Button, "notes.txt");
    app
}

/// The window with the menu open, by the key for it.
fn open_by_key() -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Files);
    app.press("Tab");
    app.press("Shift+F10");
    app
}

fn focused(app: &mut TestApp) -> String {
    app.focused().map_or_else(String::new, |found| found.text())
}

#[test]
fn the_icons_stand_in_one_row_over_the_width_of_the_menu() {
    let mut app = open();
    let mut place = |name| app.find(Role::MenuItem, name).place().expect("it shows");
    let (cut, trash, copy, open) =
        (place("Cut"), place("Move to Trash"), place("Copy"), place("Open"));
    assert_eq!((cut[1], cut[2]), (copy[1], copy[2]), "one height and one width");
    assert!(cut[0] < trash[0] && trash[0] < copy[0]);
    assert!((copy[0] + copy[2] - (open[0] + open[2])).abs() <= 1, "{copy:?} over {open:?}");
    assert!(open[1] > cut[1] + cut[3], "the line is between them");
}

#[test]
fn a_menu_that_a_key_opened_is_on_its_first_line_with_the_row_one_step_up() {
    let mut app = open_by_key();
    assert_eq!(focused(&mut app), "Open");
    app.advance(Duration::from_secs(2));
    assert_eq!(app.surfaces().len(), 1, "no tip lies over the menu");
    app.press("Up");
    assert_eq!(focused(&mut app), "Cut");
    app.press("Down");
    app.press("Enter");
    assert_eq!(RAN.with_borrow(Clone::clone), [Do::Open]);
}

#[test]
fn left_and_right_go_along_the_row_and_down_leaves_it() {
    let mut app = open();
    app.press("Home");
    assert_eq!(focused(&mut app), "Cut");
    app.press("Right");
    assert_eq!(focused(&mut app), "Copy", "what cannot be done now is passed over");
    app.press("Right");
    assert_eq!(focused(&mut app), "Copy");
    app.press("Down");
    assert_eq!(focused(&mut app), "Open");
    app.press("Up");
    assert_eq!(focused(&mut app), "Cut", "the row begins at its first");
    app.press("Up");
    assert_eq!(focused(&mut app), "View");
    app.press("Down");
    app.press("Enter");
    assert_eq!(RAN.with_borrow(Clone::clone), [Do::Cut]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn in_a_menu_that_a_press_opened_the_arrows_begin_at_an_end_of_the_row() {
    for (arrow, first) in [("Right", "Cut"), ("Left", "Copy"), ("Down", "Cut")] {
        let mut app = open();
        app.press(arrow);
        assert_eq!(focused(&mut app), first, "{arrow}");
    }
}

#[test]
fn one_escape_closes_the_menu_and_the_tip_of_the_icon_it_is_on() {
    let mut app = open();
    app.press("Home");
    app.advance(Duration::from_millis(600));
    assert_eq!(app.surfaces().len(), 2, "the menu, and the tip over it");
    app.press("Escape");
    assert!(app.surfaces().is_empty());
}

#[test]
fn an_icon_has_its_words_and_keys_as_its_tip_and_what_is_dimmed_its_reason() {
    let mut app = open();
    app.hover(Role::MenuItem, "Cut");
    app.advance(Duration::from_secs(2));
    assert_eq!(app.surfaces().len(), 2, "the menu and the tip");
    app.expect(Role::Label, "Cut (Ctrl+X)");
    let mut top = |role, words| app.find(role, words).place().expect("it shows")[1];
    let (tip, icon) = (top(Role::Label, "Cut (Ctrl+X)"), top(Role::MenuItem, "Cut"));
    assert!(tip < icon, "it covers no line of the menu");
    app.hover(Role::MenuItem, "Move to Trash");
    app.advance(Duration::from_secs(2));
    app.expect(Role::Label, "It belongs to the system");
    app.hover(Role::MenuItem, "Open");
    app.advance(Duration::from_secs(2));
    assert_eq!(app.surfaces().len(), 1, "what has its words needs no tip");
}

#[test]
fn the_choice_made_has_a_dot() {
    let mut app = open();
    app.click(Role::MenuItem, "View");
    assert!(app.find(Role::RadioMenuItem, "Large icons").is_checked());
    assert!(!app.find(Role::RadioMenuItem, "Small icons").is_checked());
    app.click(Role::RadioMenuItem, "Small icons");
    assert_eq!(RAN.with_borrow(Clone::clone), [Do::Look(false)]);
}
