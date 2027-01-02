// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What came at the end that a list follows (`news.rs`): the lines of a
//! log, oldest first and newest first, while the person is at the newest
//! and once they scrolled away.

use std::time::Duration;

use super::{list, table, table_column};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::layout::{Edge, Vector};
use crate::style::Scheme;
use crate::testing::{TestApp, Variants};
use crate::widget::Direction;
use crate::{Attributes, Commands, Component, Cx, Keys, Text, text};

#[derive(Clone, Debug, PartialEq)]
enum Written {
    /// This many lines came.
    Lines(u32),
    /// The oldest of this many lines were thrown away.
    Trimmed(u32),
    /// Other lines are shown, as of a search.
    Others,
}

impl Commands for Written {
    fn id(&self) -> &'static str {
        match self {
            Written::Lines(_) => "log.lines",
            Written::Trimmed(_) => "log.trimmed",
            Written::Others => "log.others",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// The lines of a log by their numbers.
struct Log {
    first: u32,
    end: u32,
    newest: Edge,
    table: bool,
}

fn new_lines(count: usize) -> Text {
    Text::data(&format!("{count} new lines"))
}

impl Log {
    fn app(newest: Edge) -> TestApp {
        Log::shown(newest, false)
    }

    fn shown(newest: Edge, table: bool) -> TestApp {
        let mut app = TestApp::showing(Log { first: 0, end: 100, newest, table });
        app.resize(300, 200);
        app.find(if table { Role::Table } else { Role::List }, "Log");
        app
    }

    fn lines(&self) -> Keys<u32> {
        if self.newest == Edge::Top {
            (self.first..self.end).rev().collect()
        } else {
            (self.first..self.end).collect()
        }
    }
}

impl Component for Log {
    type Command = Written;

    fn view(&self) -> Element<Written> {
        let named = Text::verbatim("Log");
        let words = |_: &Log, line: &u32| text(name(*line));
        if self.table {
            table(Log::lines, [table_column(Text::verbatim("Line"), words)])
                .row_name(|_: &Log, line: &u32| Text::data(&name(*line)))
                .anchor(self.newest)
                .tells_new(new_lines)
                .accessible_name(named)
        } else {
            list(Log::lines, words).anchor(self.newest).tells_new(new_lines).accessible_name(named)
        }
    }

    fn run(&mut self, command: Written, _cx: &mut Cx<Log>) {
        match command {
            Written::Lines(lines) => self.end += lines,
            Written::Trimmed(lines) => self.first += lines,
            Written::Others => (self.first, self.end) = (self.end + 1_000, self.end + 1_100),
        }
    }
}

fn name(line: u32) -> String {
    format!("Line {line}")
}

/// Scrolls a little way from the newest line, and gives the place of the
/// line `line`, which then shows.
fn scrolled_away(app: &mut TestApp, newest: Edge, line: u32) -> i32 {
    let away = if newest == Edge::Top { 120.0 } else { -120.0 };
    app.scroll(Role::List, "Log", Vector::new(0.0, away));
    app.settle();
    top(app, line)
}

fn top(app: &mut TestApp, line: u32) -> i32 {
    app.find(Role::ListItem, &name(line)).place().expect("a place")[1]
}

const EDGES: [Edge; 2] = [Edge::Bottom, Edge::Top];

#[test]
fn the_newest_line_shows_while_the_person_is_at_it() {
    for newest in EDGES {
        let mut app = Log::app(newest);
        app.run(Written::Lines(3));
        app.expect(Role::ListItem, "Line 102");
        app.expect_none(Role::Button, "3 new lines");
    }
}

#[test]
fn nothing_moves_once_the_person_scrolled_away_and_a_button_counts_what_came() {
    for newest in EDGES {
        let mut app = Log::app(newest);
        let at = scrolled_away(&mut app, newest, 92);
        app.run(Written::Lines(7));
        assert_eq!(top(&mut app, 92), at, "{newest:?}");
        app.expect(Role::Button, "7 new lines");
        app.run(Written::Lines(5));
        assert_eq!(top(&mut app, 92), at, "{newest:?}");
        app.expect(Role::Button, "12 new lines");
    }
}

#[test]
fn a_press_on_the_button_or_the_key_goes_to_the_newest_line() {
    for newest in EDGES {
        for pressed in [true, false] {
            let mut app = Log::app(newest);
            if !pressed {
                app.press("Tab");
            }
            scrolled_away(&mut app, newest, 92);
            app.run(Written::Lines(12));
            if pressed {
                app.click(Role::Button, "12 new lines");
            } else {
                app.press(if newest == Edge::Top { "Home" } else { "End" });
            }
            app.settle();
            app.expect(Role::ListItem, "Line 111");
            app.expect_none(Role::Button, "12 new lines");
            app.run(Written::Lines(1));
            app.expect(Role::ListItem, "Line 112");
        }
    }
}

#[test]
fn scrolling_back_to_the_newest_line_takes_the_button_away() {
    let mut app = Log::app(Edge::Bottom);
    scrolled_away(&mut app, Edge::Bottom, 92);
    app.run(Written::Lines(1));
    app.expect(Role::Button, "1 new lines");
    app.scroll(Role::List, "Log", Vector::new(0.0, 1_000.0));
    app.settle();
    app.expect(Role::ListItem, "Line 100");
    app.expect_none(Role::Button, "1 new lines");
}

#[test]
fn lines_thrown_away_at_the_other_end_change_no_count() {
    let mut app = Log::app(Edge::Bottom);
    let at = scrolled_away(&mut app, Edge::Bottom, 92);
    app.run(Written::Lines(4));
    app.run(Written::Trimmed(30));
    assert_eq!(top(&mut app, 92), at);
    app.expect(Role::Button, "4 new lines");
}

#[test]
fn other_lines_are_no_new_ones() {
    let mut app = Log::app(Edge::Bottom);
    scrolled_away(&mut app, Edge::Bottom, 92);
    app.run(Written::Lines(4));
    app.run(Written::Others);
    app.expect_none(Role::Button, "4 new lines");
    app.expect_none(Role::Button, "100 new lines");
}

#[test]
fn the_reader_hears_of_new_lines_now_and_then_and_only_at_the_newest() {
    let heard = |app: &mut TestApp| -> Vec<String> {
        app.announcements().into_iter().map(|said| said.text).collect()
    };
    let mut app = Log::app(Edge::Bottom);
    app.run(Written::Lines(2));
    assert_eq!(heard(&mut app), ["2 new lines"]);
    for _ in 0..9 {
        app.advance(Duration::from_secs(1));
        app.run(Written::Lines(1));
    }
    assert_eq!(heard(&mut app), ["2 new lines"], "it was said a moment ago");
    app.advance(Duration::from_secs(1));
    assert_eq!(heard(&mut app), ["2 new lines", "9 new lines"]);
    app.advance(Duration::from_secs(20));
    scrolled_away(&mut app, Edge::Bottom, 105);
    app.run(Written::Lines(5));
    app.advance(Duration::from_secs(20));
    assert_eq!(heard(&mut app).len(), 2, "the person reads other lines");
}

#[test]
fn the_button_over_the_lines_of_a_log() {
    let mut app = Log::shown(Edge::Bottom, true);
    app.scroll(Role::Table, "Log", Vector::new(0.0, -120.0));
    app.run(Written::Lines(12));
    app.settle();
    let light = Variants::one(Scheme::Light, 100, Direction::RightToLeft);
    let contrast = Variants::one(Scheme::HighContrast, 200, Direction::LeftToRight);
    app.snapshot("list-news");
    app.snapshot_in("list-news", light | contrast);
}
