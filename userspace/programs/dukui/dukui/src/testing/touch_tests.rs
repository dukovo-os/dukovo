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
use crate::host::LONG_PRESS;
use crate::layout::Length;
use crate::widget::PointerPhase;
use crate::{Attributes, Commands, Component, Cx, Text, button, canvas, col, dialog, text};

thread_local! {
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum Tap {
    Go,
    /// Opens the dialog.
    Ask,
    /// What the pad says as the finger lifts, and as it is taken away.
    Lift,
    Lost,
}

impl Commands for Tap {
    fn id(&self) -> &'static str {
        match self {
            Tap::Go => "tap.go",
            Tap::Ask => "tap.ask",
            Tap::Lift => "tap.lift",
            Tap::Lost => "tap.lost",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Go"))
    }
}

#[derive(Default)]
struct Taps {
    asking: bool,
}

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
            text(Text::verbatim("Held")).context_menu(Taps::menu),
            pad()
        ]
        .dialog(self.asking.then(|| dialog(text(Text::verbatim("Sure?"))).button(Tap::Go)))
    }

    fn run(&mut self, command: Tap, _cx: &mut Cx<Taps>) {
        self.asking |= command == Tap::Ask;
        RAN.with_borrow_mut(|ran| ran.push(command.id()));
    }
}

/// A canvas that answers the press of every button, not only the primary.
fn pad() -> impl IntoElement<Tap> {
    canvas(|_, _| {})
        .describe(Text::verbatim("Pad"))
        .on_pointer(|event| match event.phase() {
            PointerPhase::Down => Some(Tap::Go),
            PointerPhase::Up => Some(Tap::Lift),
            PointerPhase::Cancel => Some(Tap::Lost),
            _ => None,
        })
        .width(Length::Fixed(100.0))
        .height(Length::Fixed(100.0))
}

/// The button's place on screen, in points: x, y, width and height.
fn go_place(app: &mut TestApp) -> [i32; 4] {
    let id = app.find(Role::Button, "Go").id();
    app.tree().node(id).and_then(|node| node.at).expect("the button has a place")
}

#[test]
fn a_tap_beside_a_small_control_lands_on_it() {
    let mut app = TestApp::showing(Taps::default());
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
    let mut app = TestApp::showing(Taps::default());
    let [x, y, ..] = go_place(&mut app);
    app.tap_at((f64::from(x) + 300.0, f64::from(y) + 300.0));
    assert!(RAN.with_borrow_mut(std::mem::take).is_empty());
}

#[test]
fn a_finger_held_on_an_element_opens_its_context_menu() {
    let mut app = TestApp::showing(Taps::default());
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
    let mut app = TestApp::showing(Taps::default());
    app.long_press(Role::Button, "Go");
    assert_eq!(RAN.with_borrow_mut(std::mem::take), ["tap.go"]);
}

#[test]
fn a_finger_held_as_a_dialog_opens_opens_no_menu_behind_it() {
    let mut app = TestApp::showing(Taps::default());
    let held = app.middle_of(Role::Label, "Held");
    app.touch(held, true);
    app.run(Tap::Ask);
    app.settle();
    app.advance(LONG_PRESS);
    app.settle();
    assert_eq!(app.surfaces().len(), 1, "the dialog's alone");
    app.expect_none(Role::MenuItem, "Go");
}

#[test]
fn a_finger_held_on_a_control_with_no_menu_is_one_press_of_the_primary_button() {
    let mut app = TestApp::showing(Taps::default());
    app.long_press(Role::Image, "Pad");
    assert_eq!(RAN.with_borrow_mut(std::mem::take), ["tap.go", "tap.lift"]);
}
