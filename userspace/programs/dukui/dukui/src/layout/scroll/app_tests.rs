// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.scroll_to` on a scroll and on a list in an app's window: it moves
//! them to an edge after the views the command rebuilds, and the wheel moves
//! a scroll by lines.

use crate::access::Role;
use crate::collection::list;
use crate::element::{Element, IntoElement};
use crate::layout::{Arrangement, Edge, arrange, scroll};
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Keys, Text, text};

/// How many lines the pane holds.
const LINES: usize = 100;

#[derive(Clone, Debug, PartialEq)]
enum Pane {
    ScrollTo(Edge),
    ScrollToMissing,
    Open,
}

impl Commands for Pane {
    fn id(&self) -> &'static str {
        match self {
            Pane::ScrollTo(_) => "pane.scroll-to",
            Pane::ScrollToMissing => "pane.scroll-to-missing",
            Pane::Open => "pane.open",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// Lines of text in a scroll named `pane`, shown once opened.
struct Lines {
    opened: bool,
}

impl Component for Lines {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        if !self.opened {
            return text(Text::verbatim("Closed")).into_element();
        }
        let lines = (0..LINES).map(|line| text(format!("Line {line}")).into_element());
        scroll(arrange(Arrangement::Col, lines)).id("pane")
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Lines>) {
        match command {
            Pane::ScrollTo(edge) => cx.scroll_to("pane", edge),
            Pane::ScrollToMissing => cx.scroll_to("nothing", Edge::Top),
            Pane::Open => {
                self.opened = true;
                cx.scroll_to("pane", Edge::Bottom);
            }
        }
    }
}

/// Numbered rows in a list named `rows`.
struct Rows {
    ids: Keys<u32>,
}

impl Rows {
    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }
}

impl Component for Rows {
    type Command = Pane;

    fn view(&self) -> Element<Pane> {
        list(Rows::ids, |_: &Rows, id: &u32| text(format!("Row {id}")).into_element())
            .accessible_name(Text::verbatim("Rows"))
            .id("rows")
    }

    fn run(&mut self, command: Pane, cx: &mut Cx<Rows>) {
        if let Pane::ScrollTo(edge) = command {
            cx.scroll_to("rows", edge);
        }
    }
}

fn pane(opened: bool) -> TestApp {
    let mut app = TestApp::showing(Lines { opened });
    app.resize(300, 200);
    app
}

/// Where the line `number` is in the window, from the window's top.
fn line_top(app: &mut TestApp, number: usize) -> i32 {
    app.find(Role::Label, &format!("Line {number}")).place().expect("the line has a place")[1]
}

#[test]
fn cx_scroll_to_moves_a_scroll_to_the_end_it_names() {
    let mut app = pane(true);
    let first = line_top(&mut app, 0);
    assert!(line_top(&mut app, LINES - 1) > 200, "the last line is below the view");
    app.run(Pane::ScrollTo(Edge::Bottom));
    let last = line_top(&mut app, LINES - 1);
    assert!((100..200).contains(&last), "the last line shows at the view's bottom: {last}");
    assert!(line_top(&mut app, 0) < 0, "the first line is above the view");
    app.run(Pane::ScrollTo(Edge::Top));
    assert_eq!(line_top(&mut app, 0), first);
}

#[test]
fn cx_scroll_to_may_name_a_scroll_the_same_command_s_new_view_makes() {
    let mut app = pane(false);
    app.expect(Role::Label, "Closed");
    app.run(Pane::Open);
    let last = line_top(&mut app, LINES - 1);
    assert!((100..200).contains(&last), "the new scroll starts at its end: {last}");
}

#[test]
fn a_name_that_is_no_scroll_moves_nothing_and_breaks_nothing() {
    let mut app = pane(true);
    let before = line_top(&mut app, 3);
    app.run(Pane::ScrollToMissing);
    assert_eq!(line_top(&mut app, 3), before);
}

#[test]
fn an_edge_along_an_axis_the_scroll_lacks_moves_nothing() {
    let mut app = pane(true);
    let before = line_top(&mut app, 3);
    app.run(Pane::ScrollTo(Edge::End));
    assert_eq!(line_top(&mut app, 3), before);
}

#[test]
fn cx_scroll_to_moves_a_list_to_its_end_and_back() {
    let mut app = TestApp::showing(Rows { ids: (1..=1_000).collect() });
    app.resize(300, 200);
    app.expect(Role::ListItem, "Row 1");
    app.run(Pane::ScrollTo(Edge::Bottom));
    app.expect(Role::ListItem, "Row 1000");
    app.expect_none(Role::ListItem, "Row 1");
    app.run(Pane::ScrollTo(Edge::Top));
    app.expect(Role::ListItem, "Row 1");
    app.expect_none(Role::ListItem, "Row 1000");
}
