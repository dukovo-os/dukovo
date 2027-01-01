// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text whose numbers count, as it is drawn on their way, what is beside
//! it meanwhile, and what a screen reader has of it.

use std::cell::Cell;
use std::time::Duration;

use dukui_render::golden;
use dukui_render::tiles::CallingThread;
use dukui_tokens::Token;

use crate::access::Role;
use crate::controls::golden::sheets_after;
use crate::controls::text;
use crate::element::{Element, IntoElement};
use crate::format::number;
use crate::layout::Size;
use crate::testing::TestApp;
use crate::widget::probe::probe;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{Attributes, Commands, Component, Cx, Text, col, row};

type E = Element<()>;

const SIZE: Size = Size::new(200.0, 40.0);
const HALF: Duration = Duration::from_millis(300);

fn window(view: &E) -> WindowTree {
    let mut window = WindowTree::new(Env::for_tests());
    shown(&mut window, view);
    window
}

fn shown(window: &mut WindowTree, view: &E) {
    window.show(&view.node);
    window.layout(SIZE);
}

/// The window once its clock is at `now`.
fn at(window: &mut WindowTree, now: Duration) -> Vec<u8> {
    window.tick_widgets(now);
    window.layout(SIZE);
    pixels(window)
}

fn pixels(window: &mut WindowTree) -> Vec<u8> {
    let scene = window.paint();
    let renderer = golden::scalar_renderer();
    golden::draw(&scene, SIZE.width, SIZE.height, &renderer, &CallingThread).data
}

/// A score of `points`, and what is beside it.
fn score(points: i64) -> E {
    row![text(number(points)).rolling(), probe::<()>(20.0, 20.0)]
}

/// The place of what is beside the score.
fn beside(window: &WindowTree) -> f64 {
    window.root().unwrap().children[1].place.left()
}

#[test]
fn a_new_number_has_its_room_at_once_and_is_drawn_where_the_count_is() {
    let mut counts = window(&score(0));
    let before = beside(&counts);
    shown(&mut counts, &score(1_000));
    let mut still = window(&score(1_000));
    assert!(beside(&counts) > before);
    assert_eq!(beside(&counts), beside(&still));

    // Six tenths of a second, the first half of which is seven eighths of it.
    assert_ne!(at(&mut counts, Duration::ZERO), pixels(&mut still));
    let half = at(&mut counts, HALF);
    let there: E = row![text(number(875)).rolling()];
    // The number alone: what is beside it stands farther on.
    let digits = |all: &[u8]| -> Vec<u8> {
        let row = SIZE.width as usize * 4;
        let score = before as usize * 4;
        all.chunks(row).flat_map(|row| row[..score].to_vec()).collect()
    };
    assert_eq!(digits(&half), digits(&pixels(&mut window(&there))));
    assert_eq!(at(&mut counts, HALF * 2), pixels(&mut still));
    assert_eq!(counts.widgets_due(), None);
}

#[test]
fn a_smaller_number_gives_its_room_back_once_it_is_there() {
    let mut counts = window(&score(1_000));
    let before = beside(&counts);
    shown(&mut counts, &score(0));
    at(&mut counts, Duration::ZERO);
    at(&mut counts, HALF);
    assert_eq!(beside(&counts), before);
    at(&mut counts, HALF * 2);
    assert_eq!(beside(&counts), beside(&window(&score(0))));
}

#[test]
fn a_number_that_changes_on_the_way_goes_on_from_there() {
    let mut counts = window(&score(0));
    shown(&mut counts, &score(1_000));
    at(&mut counts, Duration::ZERO);
    let half = at(&mut counts, HALF);
    shown(&mut counts, &score(1_001));
    assert_eq!(pixels(&mut counts), half);
    at(&mut counts, HALF);
    // A view that says the same does not begin anew.
    shown(&mut counts, &score(1_001));
    assert_eq!(at(&mut counts, HALF * 3), pixels(&mut window(&score(1_001))));
}

#[test]
fn with_reduced_motion_a_number_is_there_at_once() {
    let mut env = Env::for_tests();
    env.reduce_motion = true;
    let mut still = WindowTree::new(env);
    shown(&mut still, &row![text(number(1_000)).rolling_from(0), probe::<()>(20.0, 20.0)]);
    assert_eq!(still.widgets_due(), None);
    shown(&mut still, &score(500));
    assert_eq!(still.widgets_due(), None);
    assert_eq!(pixels(&mut still), pixels(&mut window(&score(500))));
}

/// The results of a game, whose points a command sets.
struct Results(Cell<u32>);

#[derive(Clone, Debug, PartialEq)]
struct Win;

impl Commands for Win {
    fn id(&self) -> &'static str {
        "results.win"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Win"))
    }
}

impl Component for Results {
    type Command = Win;

    fn view(&self) -> Element<Win> {
        text(number(self.0.get())).rolling_from(0).into_element()
    }

    fn run(&mut self, _command: Win, _cx: &mut Cx<Results>) {
        self.0.set(self.0.get() + 2_000);
    }
}

#[test]
fn the_reader_has_the_last_number_from_the_first_moment_and_hears_none_on_the_way() {
    let mut app = TestApp::showing(Results(Cell::new(1_500)));
    app.expect(Role::Label, "1,500");
    app.run(Win);
    app.expect(Role::Label, "3,500");
    app.advance(HALF);
    app.expect(Role::Label, "3,500");
    app.expect(Role::Label, "3,500");
    assert!(app.announcements().is_empty());
    app.check_accessibility();
}

#[test]
fn settle_lets_a_number_arrive() {
    let mut app = TestApp::showing(Results(Cell::new(1_500)));
    let first = app.drawn_twice();
    app.settle();
    let settled = app.drawn_twice();
    assert_ne!(settled, first);
    app.advance(HALF * 3);
    assert_eq!(app.drawn_twice(), settled);
}

#[test]
fn it_is_drawn_on_its_way_up_and_down() {
    let points = "test-points = { $player } has { $points } points\n";
    let points = Text::message_in("test-points", points).arg("player", "Ada").arg("points", 120);
    let view: E = col![
        text(number(1_250)).display().rolling_from(0),
        text(number(20)).display().rolling_from(2_000),
        text(points).filled_in(Token::Accent).rolling_from(0),
    ]
    .padding(8.0);
    let size = Size::new(150.0, 110.0);
    sheets_after("text-rolling", size, &view, &|window| {
        window.tick_widgets(Duration::ZERO);
        window.tick_widgets(Duration::from_millis(150));
        window.layout(size);
    });
}
