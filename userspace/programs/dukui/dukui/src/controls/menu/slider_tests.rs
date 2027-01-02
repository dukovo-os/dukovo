// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A line of a menu that is a slider: what sets its value by keys, pointer
//! and screen reader, what leaves it, and what it does while it cannot run.

use std::cell::RefCell;

use super::slider_item;
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::window_tree::env::Direction;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col, menu};
use dukui_render::geometry::Vector;

#[derive(Clone, Debug, PartialEq)]
enum Do {
    File,
    Size(u16),
    Open,
}

impl Commands for Do {
    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn id(&self) -> &'static str {
        match self {
            Do::File => "test.file",
            Do::Size(_) => "test.size",
            Do::Open => "test.open",
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Do::File => "notes.txt",
            Do::Size(_) => "Icon size",
            Do::Open => "Open",
        }))
    }
}

struct Files {
    size: u16,
    locked: bool,
}

thread_local! {
    /// The commands the window ran, in order.
    static RAN: RefCell<Vec<Do>> = const { RefCell::new(Vec::new()) };
}

impl Component for Files {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let menu =
            crate::context_menu![menu::item(Do::Open), slider_item(self.size, 16..=116, Do::Size),];
        col![button(Do::File).context_menu(menu)].padding(200.0).into_element()
    }

    fn run(&mut self, command: Do, _cx: &mut Cx<Files>) {
        if let Do::Size(size) = command {
            self.size = size;
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }

    fn command_state(&self, command: &Do) -> CommandState {
        match command {
            Do::Size(_) if self.locked => {
                CommandState::unavailable(Text::verbatim("The list has no icons"))
            }
            _ => CommandState::available(),
        }
    }
}

/// The window with the menu open, on its first line.
fn open(locked: bool) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Files { size: 66, locked });
    app.find(Role::Button, "notes.txt").perform(Action::Focus);
    app.press("Shift+F10");
    app
}

fn value(app: &mut TestApp) -> String {
    app.find(Role::Slider, "Icon size").value()
}

fn ran() -> Vec<Do> {
    RAN.with_borrow(Clone::clone)
}

#[test]
fn left_and_right_change_the_lit_line_and_up_leaves_it() {
    let mut app = open(false);
    app.press("Down");
    app.press("Right");
    app.press("Right");
    assert_eq!(value(&mut app), "68");
    app.press("Left");
    assert_eq!(value(&mut app), "67");
    assert_eq!(ran(), [Do::Size(67), Do::Size(68), Do::Size(67)]);
    // Enter has nothing to run there, and the menu stays.
    app.press("Enter");
    assert_eq!(value(&mut app), "67");
    app.press("Up");
    app.press("Enter");
    assert_eq!(ran().last(), Some(&Do::Open));
}

#[test]
fn a_line_that_is_not_lit_keeps_its_value() {
    let mut app = open(false);
    app.press("Right");
    assert_eq!(ran(), []);
}

#[test]
fn right_to_left_the_arrows_turn_round() {
    let mut app = TestApp::showing(Files { size: 66, locked: false });
    RAN.with_borrow_mut(Vec::clear);
    app.set_direction(Direction::RightToLeft);
    app.find(Role::Button, "notes.txt").perform(Action::Focus);
    app.press("Shift+F10");
    app.press("Down");
    app.press("Left");
    assert_eq!(value(&mut app), "67");
}

#[test]
fn the_screen_reader_sets_it_and_a_press_on_the_track_does_too() {
    let mut app = open(false);
    app.find(Role::Slider, "Icon size").perform(Action::Increment);
    app.find(Role::Slider, "Icon size").perform(Action::SetValue(1000.0));
    assert_eq!(value(&mut app), "116");
    // The label is no part of the track, and the menu stays for a press on it.
    let [x, y, wide, high] = app.find(Role::Slider, "Icon size").place().expect("it shows");
    let across = |part: f64| (f64::from(x) + part, f64::from(y) + f64::from(high) / 2.0);
    app.drag_by(across(30.0), Vector::new(0.0, 0.0));
    assert_eq!(value(&mut app), "116");
    // The track ends before the value, which is at the item's end.
    app.drag_by(across(f64::from(wide) - 135.0), Vector::new(0.0, 0.0));
    assert!(value(&mut app).parse::<u16>().unwrap() < 40);
}

#[test]
fn a_line_that_cannot_run_keeps_its_value_and_says_why() {
    let mut app = open(true);
    app.press("Down");
    app.press("Right");
    assert_eq!(app.find(Role::Slider, "Icon size").reason(), "The list has no icons");
    assert_eq!(ran(), []);
}

#[test]
fn the_menu_with_a_slider_is_read_by_the_screen_reader() {
    let mut app = open(false);
    app.check_accessibility();
}
