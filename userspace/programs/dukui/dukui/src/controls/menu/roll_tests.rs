// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu with more items than its room beside the taskbar has, as a person
//! goes through it: with the wheel, with the keyboard and with the pointer on
//! its ends.

use std::cell::Cell;
use std::time::Duration;

use super::rolls::STRIP;
use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::i18n::Translations;
use crate::layout::{Size, Vector};
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Text, button, menu};

/// How many programs the menu offers.
const ALL: u8 = 30;

#[derive(Clone, Debug, PartialEq)]
struct Open(u8);

impl Commands for Open {
    fn id(&self) -> &'static str {
        "test.open"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::from(name(self.0)))
    }
}

fn name(number: u8) -> String {
    format!("Program {number}")
}

thread_local! {
    /// The program that was opened last.
    static OPENED: Cell<Option<u8>> = const { Cell::new(None) };
}

fn programs() -> menu::Menu<Open> {
    menu::Menu::untitled(|entries| {
        (1..=ALL).for_each(|program| entries.push(menu::item(Open(program))));
    })
}

struct Programs;

impl Component for Programs {
    type Command = Open;

    fn view(&self) -> Element<Open> {
        button(Open(0)).context_menu(programs())
    }

    fn run(&mut self, Open(program): Open, _cx: &mut Cx<Programs>) {
        OPENED.set(Some(program));
    }
}

/// The menu, open in a room of 640 by 400.
fn open() -> TestApp {
    OPENED.set(None);
    let mut app = TestApp::showing(Programs);
    app.set_room(640, 400);
    app.resize(640, 300);
    app.right_click(Role::Button, &name(0));
    app
}

/// How far from the menu's top the item of `number` begins and ends.
fn ends(app: &mut TestApp, number: u8) -> (i32, i32) {
    let [_, menu, ..] = app.find(Role::Menu, "").place().expect("the menu is laid out");
    let [_, top, _, height] =
        app.find(Role::MenuItem, &name(number)).place().expect("it is laid out");
    (top - menu, top - menu + height)
}

/// How high the menu is.
fn height(app: &mut TestApp) -> u32 {
    let (window, _) = app.surfaces()[0];
    app.surface_size(window).expect("the menu has a size").1
}

#[test]
fn it_is_no_higher_than_its_room_and_says_all_its_items() {
    let mut app = open();
    assert_eq!(height(&mut app), 400);
    assert_eq!(app.find(Role::Menu, "").items().len(), usize::from(ALL));
    assert_eq!(ends(&mut app, 1).0, 4);
    assert!(ends(&mut app, ALL).0 > 400);
    app.check_accessibility();
}

#[test]
fn the_wheel_scrolls_it_to_its_ends_and_the_item_under_the_pointer_opens() {
    let mut app = open();
    app.scroll(Role::MenuItem, &name(3), Vector::new(0.0, 100.0));
    assert_eq!(ends(&mut app, 1).0, 4 - 100);
    app.scroll(Role::MenuItem, &name(9), Vector::new(0.0, 5_000.0));
    assert_eq!(ends(&mut app, ALL).1, 400 - 4);
    app.click(Role::MenuItem, &name(ALL));
    assert_eq!(OPENED.get(), Some(ALL));
}

#[test]
fn the_keyboard_and_the_screen_reader_bring_an_item_into_sight() {
    let mut app = open();
    app.press("End");
    assert_eq!(app.focused().map(|item| item.text()), Some(name(ALL)));
    assert_eq!(ends(&mut app, ALL).1, 400 - 4);
    for _ in 0..16 {
        app.press("Up");
    }
    // Clear of the strip that says there is more above.
    assert_eq!(app.focused().map(|item| item.text()), Some(name(ALL - 16)));
    assert_eq!(f64::from(ends(&mut app, ALL - 16).0), STRIP);
    app.press("Home");
    assert_eq!(ends(&mut app, 1).0, 4);
    app.find(Role::MenuItem, &name(20)).perform(Action::Focus);
    assert_eq!(f64::from(ends(&mut app, 20).1), 400.0 - STRIP);
}

#[test]
fn the_pointer_on_an_end_scrolls_it_while_it_rests_there_and_a_press_does_nothing() {
    let mut app = open();
    let [left, top, ..] = app.find(Role::Menu, "").place().expect("the menu is laid out");
    let foot = (f64::from(left + 50), f64::from(top) + 400.0 - STRIP / 2.0);
    app.press_at(foot);
    app.release_at(foot);
    assert_eq!((OPENED.get(), app.surfaces().len()), (None, 1));
    let before = ends(&mut app, 1).0;
    for _ in 0..10 {
        app.advance(Duration::from_millis(20));
    }
    let moved = before - ends(&mut app, 1).0;
    assert!((40..=70).contains(&moved), "it moved {moved} in a fifth of a second");
    app.hover(Role::MenuItem, &name(10));
    let at = ends(&mut app, 1).0;
    app.advance(Duration::from_secs(1));
    assert_eq!(ends(&mut app, 1).0, at);
}

#[test]
fn a_menu_with_more_above_and_below_in_its_variants() {
    let link = super::spec::Link::new();
    let node = super::widget::content(&programs().specs, &link, &Translations::english(), true);
    link.rolls().fit(1_000.0, 150.0);
    link.rolls().by(60.0);
    sheets("menu-rolls", Size::new(200.0, 150.0), &Element::<Open>::from_rc(node));
}
