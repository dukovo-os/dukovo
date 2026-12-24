// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A split that runs down, as a person uses it: a list with a pane of
//! details under it, which is as high as what it holds until it is pulled
//! up.

use std::time::Duration;

use super::{DIVIDER, KEY_STEP, RAIL, pane, split};
use crate::access::{Action, Role};
use crate::layout::{Length, Vector};
use crate::testing::TestApp;
use crate::widget::Direction;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text, col, text};

/// How high the list is at the least, and the details are by themselves.
const LEAST: i32 = 100;
const DETAILS: i32 = 40;
/// How high the window is.
const HIGH: i32 = 401;

#[derive(Clone, Debug, PartialEq)]
enum Nothing {}

impl Commands for Nothing {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

struct Window {
    id: &'static str,
    collapsible: bool,
}

impl Window {
    fn showing(id: &'static str, collapsible: bool) -> TestApp {
        let mut app = TestApp::showing(Window { id, collapsible });
        app.resize(300, HIGH as u32);
        app.settle();
        app
    }
}

impl Component for Window {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        let words = |words: &'static str| text(Text::verbatim(words));
        let list = pane(col![words("Notes")].height(Length::Fill)).min_height(f64::from(LEAST));
        let details = col![words("Three notes")].min_height(f64::from(DETAILS));
        let details = pane(details).fits().title(Text::verbatim("Details"));
        let details = if self.collapsible { details.collapsible() } else { details };
        let panes = [list.title(Text::verbatim("List")).into_element(), details.into_element()];
        split(panes).down().id(self.id).into_element()
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Window>) {
        match command {}
    }
}

/// Where the pane `name` begins, and how high it is.
fn place(app: &mut TestApp, name: &str) -> (i32, i32) {
    let [_, top, _, height] = app.find(Role::Group, name).place().expect("the pane shows");
    (top, height)
}

fn drag(app: &mut TestApp, by: f64) {
    let handle = app.middle_of(Role::Separator, "Resize panes");
    app.drag_by(handle, Vector::new(0.0, by));
    // Longer than between the presses of a double-click.
    app.advance(Duration::from_secs(1));
}

#[test]
fn a_pane_that_fits_is_as_high_as_what_it_holds_under_one_that_fills_the_rest() {
    let mut app = Window::showing("down.fits", false);
    let line = DIVIDER as i32;
    assert_eq!(place(&mut app, "Details"), (HIGH - DETAILS, DETAILS));
    assert_eq!(place(&mut app, "List"), (0, HIGH - DETAILS - line));
    let [x, y, width, height] = app.find(Role::Separator, "Resize panes").place().unwrap();
    assert_eq!((x, width, height), (0, 300, 8), "the strip lies across the window");
    assert!((y + 4 - (HIGH - DETAILS)).abs() <= 1, "over the line between the two: {y}");
}

#[test]
fn a_drag_makes_the_details_higher_and_never_lower_than_what_they_hold() {
    let mut app = Window::showing("down.drag", false);
    drag(&mut app, -60.0);
    assert_eq!(place(&mut app, "Details").1, DETAILS + 60);
    drag(&mut app, -900.0);
    assert_eq!(place(&mut app, "List").1, LEAST, "the list keeps its least height");
    drag(&mut app, 900.0);
    assert_eq!(place(&mut app, "Details").1, DETAILS);
}

#[test]
fn the_up_and_down_keys_move_the_handle_whichever_way_text_runs() {
    let mut app = Window::showing("down.keys", false);
    let step = KEY_STEP as i32;
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        app.set_direction(direction);
        app.find(Role::Separator, "Resize panes").perform(Action::Focus);
        app.press("Up");
        app.press("Up");
        assert_eq!(place(&mut app, "Details").1, DETAILS + 2 * step);
        app.press("Left");
        app.press("Right");
        assert_eq!(place(&mut app, "Details").1, DETAILS + 2 * step, "the split runs down");
        app.press("Down");
        app.press("Down");
        assert_eq!(place(&mut app, "Details").1, DETAILS);
    }
}

#[test]
fn a_window_that_grows_gives_the_room_to_the_list_and_not_to_the_details() {
    let mut app = Window::showing("down.grows", false);
    drag(&mut app, -60.0);
    app.resize(300, HIGH as u32 + 200);
    app.settle();
    assert_eq!(place(&mut app, "Details").1, DETAILS + 60);
    app.resize(300, 171);
    app.settle();
    assert_eq!(place(&mut app, "List").1, LEAST, "one that shrinks takes it from the details");
}

#[test]
fn the_details_fold_to_a_rail_at_the_foot() {
    let mut app = Window::showing("down.rail", true);
    app.find(Role::Separator, "Resize panes").perform(Action::Focus);
    app.press("Enter");
    app.settle();
    let [_, top, width, height] = app.find(Role::Button, "Details").place().unwrap();
    let rail = RAIL as i32;
    assert_eq!((top, width, height), (HIGH - rail, 300, rail));
    app.snapshot("split-down-collapsed");
}
