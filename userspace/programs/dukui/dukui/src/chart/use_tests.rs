// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Charts as a person uses them: with the pointer, the keys and the screen
//! reader.

use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::rc::Rc;

use super::{Rows, bar_mark, line_mark};
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::layout::Length;
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Text, col};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Look {
    At(Option<u32>),
    Span(Option<RangeInclusive<u32>>),
    Open(u32),
    Part(RangeInclusive<u32>),
}

impl Commands for Look {
    fn id(&self) -> &'static str {
        match self {
            Look::At(_) => "look.at",
            Look::Span(_) => "look.span",
            Look::Open(_) => "look.open",
            Look::Part(_) => "look.part",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Look"))
    }
}

#[derive(Default)]
pub(super) struct Seen {
    pub(super) at: Option<u32>,
    pub(super) span: Option<RangeInclusive<u32>>,
    pub(super) said: Vec<Look>,
}

struct Speeds {
    readings: Rows<(u32, Option<f64>, f64)>,
    seen: Rc<RefCell<Seen>>,
}

impl Component for Speeds {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        let seen = self.seen.borrow();
        col![
            chart![
                line_mark(&self.readings, |one| (one.0, one.1)).series(Text::verbatim("Read")),
                line_mark(&self.readings, |one| (one.0, one.2)).series(Text::verbatim("Written")),
            ]
            .selection(seen.at, Look::At)
            .selection_range(seen.span.clone(), Look::Span)
            .on_activate(Look::Open)
            .describe(Text::verbatim("Speed"))
            .height(Length::Fixed(200.0)),
            chart![bar_mark(&self.readings, |one| (one.0, one.2))].height(Length::Fixed(160.0)),
        ]
    }

    fn run(&mut self, command: Look, _cx: &mut Cx<Speeds>) {
        let mut seen = self.seen.borrow_mut();
        seen.said.push(command.clone());
        match command {
            Look::At(at) => seen.at = at,
            Look::Span(span) => seen.span = span,
            Look::Open(_) | Look::Part(_) => {}
        }
    }
}

pub(super) fn speeds() -> (TestApp, Rc<RefCell<Seen>>) {
    let readings = (0..10)
        .map(|at| (at * 5, (at != 3).then_some(f64::from(at)), f64::from(20 - at)))
        .collect();
    let seen = Rc::new(RefCell::new(Seen::default()));
    (TestApp::showing(Speeds { readings, seen: Rc::clone(&seen) }), seen)
}

fn focus(app: &mut TestApp) {
    app.find(Role::Chart, "Speed").perform(Action::Focus);
}

#[test]
fn the_arrows_go_from_item_to_item_and_send_the_items_own_x() {
    let (mut app, seen) = speeds();
    focus(&mut app);
    for (key, at) in [
        ("Right", 0),
        ("Right", 5),
        ("Right", 10),
        ("Left", 5),
        ("End", 45),
        ("Right", 45),
        ("Home", 0),
        ("PageDown", 5),
    ] {
        app.press(key);
        assert_eq!(seen.borrow().at, Some(at), "{key}");
    }
    app.press("Escape");
    assert_eq!(seen.borrow().at, None);
}

#[test]
fn the_reader_is_told_the_item_its_series_and_where_nothing_was_read() {
    let (mut app, _) = speeds();
    focus(&mut app);
    app.press("End");
    assert_eq!(app.find(Role::Chart, "Speed").value(), "45, Read, 9");
    app.press("Down");
    assert_eq!(app.find(Role::Chart, "Speed").value(), "45, Written, 11");
    app.press("Up");
    app.run(Look::At(Some(15)));
    assert_eq!(app.find(Role::Chart, "Speed").value(), "15, Read, no reading");
    app.find(Role::Chart, "Speed").perform(Action::Increment);
    assert_eq!(app.find(Role::Chart, "Speed").value(), "20, Read, 4");
}

#[test]
fn a_chart_that_is_not_described_says_what_its_data_is() {
    let (mut app, _) = speeds();
    let said = "Bar chart. 0 to 45. 11 to 20, highest at 0.";
    assert_eq!(app.find(Role::Chart, said).value(), "");
}

#[test]
fn shift_with_the_arrows_extends_the_range_and_escape_lets_it_go() {
    let (mut app, seen) = speeds();
    focus(&mut app);
    app.run(Look::At(Some(20)));
    app.press("Shift+Right");
    app.press("Shift+Right");
    assert_eq!(seen.borrow().span, Some(20..=30));
    for _ in 0..3 {
        app.press("Shift+Left");
    }
    assert_eq!(seen.borrow().span, Some(15..=20));
    app.press("Escape");
    assert_eq!((seen.borrow().span.clone(), seen.borrow().at), (None, None));
}

#[test]
fn enter_opens_the_item_that_is_chosen_and_nothing_before_one_is() {
    let (mut app, seen) = speeds();
    focus(&mut app);
    app.press("Enter");
    assert_eq!(seen.borrow().said, []);
    app.press("End");
    app.press("Enter");
    assert_eq!(seen.borrow().said.last(), Some(&Look::Open(45)));
}

#[test]
fn ctrl_t_shows_the_data_as_a_table_and_escape_takes_it_away() {
    let (mut app, seen) = speeds();
    focus(&mut app);
    app.press("Ctrl+T");
    assert_eq!(app.surfaces().len(), 1);
    app.press("Escape");
    assert!(app.surfaces().is_empty());
    assert_eq!(seen.borrow().said, [], "the app hears nothing of it");
    app.find(Role::Chart, "Speed").perform(Action::ShowTable);
    assert_eq!(app.surfaces().len(), 1, "the reader's action shows it too");
}
