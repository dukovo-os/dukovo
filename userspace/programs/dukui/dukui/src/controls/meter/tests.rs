// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A bar that runs out, as a game shows a power: through `TestApp` on its
//! clock, and as it is drawn.

use std::rc::Rc;
use std::time::Duration;

use dukui_render::color::Color;
use dukui_tokens::Resolved;

use super::{Meter, meter};
use crate::access::Role;
use crate::controls::golden::{sheets, sheets_after};
use crate::controls::look::data_color;
use crate::controls::tests::{near, pixel, pixels, rgba, shown_in};
use crate::element::{Element, IntoElement, Kind};
use crate::layout::{Length, Size};
use crate::style::{NamedColor, Scheme};
use crate::testing::TestApp;
use crate::window_tree::env::{Env, Shared};
use crate::window_tree::{WindowTree, paint};
use crate::{Attributes, Commands, Component, Cx, Text, button, col, text};

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Pause,
    Score,
    Longer,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Pause => "power.pause",
            Cmd::Score => "power.score",
            Cmd::Longer => "power.longer",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::Pause => "Pause",
            Cmd::Score => "Score",
            Cmd::Longer => "Longer",
        }))
    }
}

/// A power that lasts, and a score whose changes build the view again.
struct Power {
    paused: bool,
    score: u32,
    lasts: u64,
    ran: Vec<Cmd>,
}

impl Default for Power {
    fn default() -> Power {
        Power { paused: false, score: 0, lasts: 8, ran: Vec::new() }
    }
}

impl Component for Power {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![
            meter(1.0, 0.0..=1.0)
                .low(0.25)
                .optimum(1.0)
                .runs_out(Duration::from_secs(self.lasts))
                .held(self.paused)
                .accessible_name(Text::verbatim("Shield")),
            text(Text::data(&format!("{} {}", self.score, self.ran.len()))),
            button(Cmd::Pause),
            button(Cmd::Score),
            button(Cmd::Longer),
        ]
        .into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Power>) {
        match command {
            Cmd::Pause => self.paused = !self.paused,
            Cmd::Score => self.score += 1,
            Cmd::Longer => self.lasts += 4,
        }
        self.ran.push(command);
    }
}

fn says(app: &mut TestApp) -> String {
    app.find(Role::Meter, "Shield").value()
}

fn seconds(app: &mut TestApp, seconds: u64) {
    app.advance(Duration::from_secs(seconds));
}

#[test]
fn it_runs_down_by_itself_and_sends_and_announces_nothing() {
    let mut app = TestApp::showing(Power::default());
    assert_eq!(says(&mut app), "8 seconds left");
    seconds(&mut app, 3);
    assert_eq!(says(&mut app), "5 seconds left");
    seconds(&mut app, 4);
    assert_eq!(says(&mut app), "1 second left");
    seconds(&mut app, 20);
    assert_eq!(says(&mut app), "0 seconds left");
    app.expect(Role::Label, "0 0");
    assert!(app.announcements().is_empty());
}

#[test]
fn the_reader_is_told_what_its_color_means_as_it_changes() {
    let mut app = TestApp::showing(Power::default());
    assert_eq!(app.find(Role::Meter, "Shield").description(), "Good");
    seconds(&mut app, 7);
    assert_eq!(app.find(Role::Meter, "Shield").description(), "Could be better");
    let running: Element<Cmd> =
        meter(1.0, 0.0..=1.0).low(0.25).runs_out(Duration::from_secs(1)).into_element();
    let Kind::Widget(kind) = &running.node.kind else { panic!("a meter is a widget") };
    assert_eq!(kind.tooltip(), None, "its tooltip is of the view, which its color is not");
}

#[test]
fn a_held_bar_stands_and_goes_on_from_there() {
    let mut app = TestApp::showing(Power::default());
    assert_eq!(says(&mut app), "8 seconds left");
    seconds(&mut app, 2);
    app.click(Role::Button, "Pause");
    seconds(&mut app, 30);
    assert_eq!(says(&mut app), "6 seconds left");
    app.click(Role::Button, "Pause");
    seconds(&mut app, 2);
    assert_eq!(says(&mut app), "4 seconds left");
}

#[test]
fn a_view_built_again_goes_on_and_another_duration_begins_anew() {
    let mut app = TestApp::showing(Power::default());
    assert_eq!(says(&mut app), "8 seconds left");
    seconds(&mut app, 3);
    app.click(Role::Button, "Score");
    assert_eq!(says(&mut app), "5 seconds left");
    app.click(Role::Button, "Longer");
    assert_eq!(says(&mut app), "12 seconds left");
}

#[test]
fn a_person_who_reduces_motion_sees_it_step_once_a_second() {
    let mut app = TestApp::showing(Power::default());
    app.set_reduce_motion(true);
    assert_eq!(says(&mut app), "8 seconds left");
    app.advance(Duration::from_millis(900));
    app.advance(Duration::from_millis(100));
    assert_eq!(says(&mut app), "7 seconds left");
}

#[test]
fn the_reader_has_its_name_and_the_window_is_accessible() {
    let mut app = TestApp::showing(Power::default());
    app.expect(Role::Meter, "Shield");
    app.check_accessibility();
}

#[test]
fn it_is_drawn_full_on_its_way_and_over() {
    let run = |held| meter(100.0, 0.0..=100.0).runs_out(Duration::from_secs(8)).held(held);
    let view: Element<Cmd> = col![
        run(false).width(Length::Fixed(170.0)),
        run(true).width(Length::Fixed(170.0)),
        run(false).low(30.0).optimum(100.0).width(Length::Fixed(170.0)),
    ]
    .padding(8.0)
    .spacing(9.0);
    // Six of the eight seconds gone, but for the bar that is held.
    sheets_after("meter_runs_out", Size::new(190.0, 70.0), &view, &|window: &mut WindowTree| {
        window.tick_widgets(Duration::ZERO);
        window.tick_widgets(Duration::from_secs(6));
        window.layout(Size::new(190.0, 70.0));
    });
}

#[test]
fn a_color_of_its_own_fills_it_where_no_threshold_says_what_the_color_means() {
    let plum = Color::hex("#3A1B4F");
    let bar = |meter: Meter| meter.width(Length::Fixed(170.0));
    let view: Element<Cmd> = col![
        bar(meter(60.0, 0.0..=100.0).fill_color(NamedColor::Purple)),
        bar(meter(80.0, 0.0..=100.0).fill_color(NamedColor::Yellow)),
        bar(meter(80.0, 0.0..=100.0).fill_color(plum)),
        bar(meter(80.0, 0.0..=100.0).fill_color(plum).low(90.0)),
    ]
    .padding(8.0)
    .spacing(9.0);
    sheets("meter_fill_color", Size::new(190.0, 90.0), &view);
}

#[test]
fn its_own_color_stands_out_from_the_track_in_each_scheme() {
    let filled = |tokens: &Resolved, scheme: Scheme, hex: &str| {
        let env = Env::new(scheme, Rc::new(tokens.clone()), &Shared::for_tests());
        let bar = meter(1.0, 0.0..=1.0).fill_color(Color::hex(hex));
        let mut window = shown_in(env, &col![bar.width(Length::Fixed(60.0))], 60.0, 20.0);
        pixel(&pixels(&mut window, 60, 20), 60, 30, 5)
    };
    for (scheme, tokens) in
        [(Scheme::Dark, Resolved::built_in()), (Scheme::Light, Resolved::built_in_light())]
    {
        let track = paint::color_named(tokens, "progress.track");
        for hex in ["#08121C", "#F4F8FC", "#7A5CFF"] {
            let wanted = data_color(Color::hex(hex), track);
            assert!(wanted.contrast(track) >= 3.0, "{hex} in {scheme:?}");
            let at = filled(tokens, scheme, hex);
            assert!(near(at, rgba(wanted)), "{hex} in {scheme:?}: {at:?}, not {wanted:?}");
        }
    }
}
