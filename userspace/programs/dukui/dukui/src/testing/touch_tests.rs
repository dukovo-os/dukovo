// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Touch through `TestApp` (section 16.3): a tap beside a small control
//! lands on it, within its 40 by 40 target, and one far from every
//! control lands on none. A finger held on an element opens its context
//! menu (section 16.6).

use std::cell::RefCell;

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{Attributes, Commands, Component, Cx, Text, button, col, text};

thread_local! {
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum Tap {
    Go,
}

impl Commands for Tap {
    fn id(&self) -> &'static str {
        "tap.go"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Go"))
    }
}

struct Taps;

impl Taps {
    #[allow(clippy::unused_self, reason = "a context menu's signature")]
    fn menu(&self) -> crate::menu::ContextMenu<Tap> {
        crate::context_menu![crate::menu::item(Tap::Go)]
    }
}

impl Component for Taps {
    type Command = Tap;

    fn view(&self) -> Element<Tap> {
        col![
            text(Text::verbatim("A heading over the button")),
            button(Tap::Go),
            text(Text::verbatim("Held")).context_menu(Taps::menu)
        ]
        .into_element()
    }

    fn run(&mut self, command: Tap, _cx: &mut Cx<Taps>) {
        RAN.with_borrow_mut(|ran| ran.push(command.id()));
    }
}

/// The button's place on screen, in points: x, y, width and height.
fn go_place(app: &mut TestApp) -> [i32; 4] {
    let id = app.find(Role::Button, "Go").id();
    app.tree().node(id).and_then(|node| node.at).expect("the button has a place")
}

#[test]
fn a_tap_beside_a_small_control_lands_on_it() {
    let mut app = TestApp::showing(Taps);
    let [x, y, width, height] = go_place(&mut app);
    assert!(height < 36, "the button is {height} points tall, under its target");
    let middle_x = f64::from(x) + f64::from(width) / 2.0;
    // Just over its top edge, within the 40 points around its middle.
    let above = f64::from(y) - 2.0;
    app.tap_at((middle_x, above));
    assert_eq!(RAN.with_borrow_mut(std::mem::take), ["tap.go"]);
    app.tap(Role::Button, "Go");
    assert_eq!(RAN.with_borrow_mut(std::mem::take), ["tap.go"]);
}

#[test]
fn a_tap_far_from_every_control_lands_on_none() {
    let mut app = TestApp::showing(Taps);
    let [x, y, ..] = go_place(&mut app);
    app.tap_at((f64::from(x) + 300.0, f64::from(y) + 300.0));
    assert!(RAN.with_borrow_mut(std::mem::take).is_empty());
}

#[test]
fn a_finger_held_on_an_element_opens_its_context_menu() {
    let mut app = TestApp::showing(Taps);
    app.tap(Role::Label, "Held");
    app.expect_none(Role::MenuItem, "Go");
    app.long_press(Role::Label, "Held");
    app.expect(Role::MenuItem, "Go");
    assert!(RAN.with_borrow_mut(std::mem::take).is_empty(), "the finger that lifts picks nothing");
    app.tap(Role::MenuItem, "Go");
    assert_eq!(RAN.with_borrow_mut(std::mem::take), ["tap.go"]);
}

#[test]
fn a_finger_held_on_a_button_without_a_menu_presses_it_as_it_lifts() {
    let mut app = TestApp::showing(Taps);
    app.long_press(Role::Button, "Go");
    assert_eq!(RAN.with_borrow_mut(std::mem::take), ["tap.go"]);
}
