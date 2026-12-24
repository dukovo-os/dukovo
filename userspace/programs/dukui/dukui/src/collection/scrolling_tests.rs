// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list of rows of different heights while fingers scroll it: a row
//! measured as it comes near the view, and items added above it, move the
//! rows that show down the content, and never on the screen.

use std::time::Duration;

use dukui_platform::PointerKind;

use super::list;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::layout::{Edge, Vector};
use crate::testing::{Modifiers, TestApp};
use crate::widget::Length;
use crate::{Attributes, Commands, Component, Cx, Text, text};

#[derive(Clone, Debug, PartialEq)]
enum Chat {
    /// Adds this many messages before the first.
    Older(u32),
    /// Adds one after the last.
    New,
    /// Adds one after the last and drops the first.
    NewForOld,
}

impl Commands for Chat {
    fn id(&self) -> &'static str {
        match self {
            Chat::Older(_) => "chat.older",
            Chat::New => "chat.new",
            Chat::NewForOld => "chat.new_for_old",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// Messages by number, from the oldest, each as tall as `height` says.
struct Messages {
    first: u32,
    end: u32,
    anchor: Edge,
    height: fn(u32) -> f64,
}

/// The even messages are three times as tall as the odd ones.
fn by_turns(number: u32) -> f64 {
    if number.is_multiple_of(2) { 60.0 } else { 20.0 }
}

fn numbers(messages: &Messages) -> Vec<u32> {
    (messages.first..messages.end).collect()
}

fn name(number: u32) -> String {
    format!("message {number}")
}

impl Component for Messages {
    type Command = Chat;

    fn view(&self) -> Element<Chat> {
        list(numbers, |messages: &Messages, number: &u32| {
            text(name(*number)).height(Length::Fixed((messages.height)(*number)))
        })
        .row_name(|_: &Messages, number: &u32| name(*number))
        .anchor(self.anchor)
        .accessible_name(Text::verbatim("Messages"))
        .into_element()
    }

    fn run(&mut self, command: Chat, _cx: &mut Cx<Messages>) {
        match command {
            Chat::Older(count) => self.first -= count,
            Chat::New => self.end += 1,
            Chat::NewForOld => {
                self.first += 1;
                self.end += 1;
            }
        }
    }
}

fn showing(anchor: Edge) -> TestApp {
    let messages = Messages { first: 1_000, end: 1_200, anchor, height: by_turns };
    let mut app = TestApp::showing(messages);
    app.resize(400, 300);
    app
}

/// How far down the window message `number` is.
fn top(app: &mut TestApp, number: u32) -> i32 {
    app.find(Role::ListItem, &name(number)).place().expect("a place")[1]
}

/// Scrolls toward the older messages by 15 px at a time, `steps` times,
/// checks that the rows follow by just that much, and gives a message
/// that then shows.
fn scrolled_back(app: &mut TestApp, steps: u32) -> u32 {
    let mut shown = 1_199;
    for step in 0..steps {
        let before = top(app, shown);
        app.scroll(Role::List, "Messages", Vector::new(0.0, -15.0));
        let after = top(app, shown);
        assert_eq!(after - before, 15, "message {shown} at step {step}");
        if after > 200 {
            shown -= 2;
        }
    }
    shown
}

#[test]
fn rows_measured_above_the_view_never_move_the_rows_under_the_fingers() {
    // The last message is at the view's end, and no row above it was
    // measured: its height is reckoned from the rows seen first.
    let mut app = showing(Edge::Bottom);
    scrolled_back(&mut app, 60);
}

#[test]
fn a_flick_to_the_top_over_rows_shorter_than_they_were_taken_for_rests_at_the_first() {
    // The messages in view are 60 high, and so are those above them taken
    // to be, which are 20 high.
    let height = |number| if number < 1_190 { 20.0 } else { 60.0 };
    let messages = Messages { first: 1_160, end: 1_200, anchor: Edge::Bottom, height };
    let mut app = TestApp::showing(messages);
    app.resize(400, 300);
    let at = app.middle_of(Role::List, "Messages");
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.flick(at, &[-90.0, -90.0, -90.0]);
    let mut first = None;
    for frame in 0..300 {
        app.advance(Duration::from_millis(16));
        let tree = app.tree();
        let mut nodes = tree.order().into_iter().filter_map(|id| tree.node(id));
        let oldest = nodes.find(|node| node.name == name(1_160));
        first = oldest.and_then(|node| node.at).map(|at| at[1]);
        assert!(first.is_none_or(|top| top <= 1), "{first:?}, past the top, at frame {frame}");
    }
    assert_eq!(first, Some(0));
}

#[test]
fn older_messages_added_above_leave_the_ones_that_show_where_they_are() {
    let mut app = showing(Edge::Bottom);
    let shown = scrolled_back(&mut app, 60);
    let before = top(&mut app, shown);
    app.run(Chat::Older(500));
    assert_eq!(top(&mut app, shown), before);
    app.scroll(Role::List, "Messages", Vector::new(0.0, -10.0));
    assert_eq!(top(&mut app, shown), before + 10, "the fingers go on from there");
}

#[test]
fn a_new_message_shows_at_the_end_while_the_list_is_there() {
    let mut app = showing(Edge::Bottom);
    let last = top(&mut app, 1_199);
    app.run(Chat::New);
    // Message 1,200 is 60 px tall and 1,199 is 20.
    assert_eq!(top(&mut app, 1_200), last + 20 - 60);
    // A log that keeps its newest lines stays at its end too.
    app.run(Chat::NewForOld);
    assert_eq!(top(&mut app, 1_201), last);
    app.run(Chat::NewForOld);
    assert_eq!(top(&mut app, 1_202), last + 20 - 60);
}

#[test]
fn rows_measured_at_two_widths_are_laid_out_for_the_places_that_sums_give_them() {
    // The rows are taller than they were taken for, so a scroll bar comes
    // and they are measured again beside it. A row's place is a sum of
    // heights, so it is not to the last bit as tall as the row was measured:
    // to measure it a third time for that is a bug, which panics here.
    let height = |number| 50.0 + f64::from(number % 7) / 7.0;
    let messages = Messages { first: 1_000, end: 1_009, anchor: Edge::Top, height };
    let mut app = TestApp::showing(messages);
    app.resize(400, 300);
    app.expect(Role::ListItem, &name(1_005));
}

#[test]
fn a_list_anchored_at_its_first_row_shows_what_comes_before_it_while_it_is_there() {
    let mut app = showing(Edge::Top);
    app.run(Chat::Older(500));
    assert_eq!(top(&mut app, 500), 0);
    app.scroll(Role::List, "Messages", Vector::new(0.0, 15.0));
    let before = top(&mut app, 502);
    app.run(Chat::Older(1));
    assert_eq!(top(&mut app, 502), before, "the person is no longer at the first row");
}
