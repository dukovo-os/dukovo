// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A range slider and a slider with its field, as a person uses them: the
//! keys, the pointer and the screen reader, each through `TestApp`.

use std::cell::Cell;
use std::ops::RangeInclusive;
use std::rc::Rc;

use dukui_render::geometry::Vector;

use super::range_slider;
use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::testing::TestApp;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, SetsValue, Text, col, form, slider,
};

#[derive(Clone, Debug, PartialEq)]
enum Years {
    Span(RangeInclusive<u32>),
    Locked(RangeInclusive<u32>),
    Volume(u32),
}

impl Commands for Years {
    fn id(&self) -> &'static str {
        match self {
            Years::Span(_) => "years.span",
            Years::Locked(_) => "years.locked",
            Years::Volume(_) => "years.volume",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Years::Span(_) => "Years",
            Years::Locked(_) => "Locked years",
            Years::Volume(_) => "Volume",
        }))
    }

    fn same_but_value(&self, other: &Years) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

impl SetsValue<RangeInclusive<u32>> for Years {
    fn with_value(self, value: RangeInclusive<u32>) -> Years {
        match self {
            Years::Span(_) => Years::Span(value),
            Years::Locked(_) => Years::Locked(value),
            other => panic!("{other:?} has no range"),
        }
    }
}

impl SetsValue<u32> for Years {
    fn with_value(self, value: u32) -> Years {
        match self {
            Years::Volume(_) => Years::Volume(value),
            other => panic!("{other:?} has no number"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Level(RangeInclusive<f64>);

impl Commands for Level {
    fn id(&self) -> &'static str {
        "level.set"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl SetsValue<RangeInclusive<f64>> for Level {
    fn with_value(self, value: RangeInclusive<f64>) -> Level {
        Level(value)
    }
}

/// What a `Panel` shows.
#[derive(Clone, Copy)]
enum Shows {
    Range,
    Gapped,
    /// With steps that are no part of the gap.
    Stepped,
    Field,
}

/// What the panel's commands set, which the test reads.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Set {
    low: u32,
    high: u32,
    volume: u32,
}

struct Panel {
    shows: Shows,
    set: Rc<Cell<Set>>,
}

impl Panel {
    fn showing(shows: Shows) -> (TestApp, Rc<Cell<Set>>) {
        let set = Rc::new(Cell::new(Set { low: 20, high: 60, volume: 50 }));
        (TestApp::showing(Panel { shows, set: Rc::clone(&set) }), set)
    }
}

impl Component for Panel {
    type Command = Years;

    fn view(&self) -> Element<Years> {
        let set = self.set.get();
        let range = || range_slider(set.low..=set.high, Years::Span).range(0..=100);
        let shown: Element<Years> = match self.shows {
            Shows::Range => {
                col![range(), range_slider(10..=20, Years::Locked).range(0..=100),].into_element()
            }
            Shows::Gapped => range().gap(30).into_element(),
            Shows::Stepped => range().gap(30).step(20).into_element(),
            Shows::Field => {
                form![slider(set.volume, Years::Volume).range(0..=100).mark(40).field()]
                    .into_element()
            }
        };
        col![shown].into_element()
    }

    fn run(&mut self, command: Years, _cx: &mut Cx<Panel>) {
        let mut set = self.set.get();
        match command {
            Years::Span(years) => (set.low, set.high) = years.into_inner(),
            Years::Volume(volume) => set.volume = volume,
            Years::Locked(_) => {}
        }
        self.set.set(set);
    }

    fn command_state(&self, command: &Years) -> CommandState {
        match command {
            Years::Locked(_) => CommandState::unavailable(Text::verbatim("Not now")),
            _ => CommandState::available(),
        }
    }
}

fn thumbs(set: &Cell<Set>) -> (u32, u32) {
    (set.get().low, set.get().high)
}

const LOW: &str = "Years, lowest";
const HIGH: &str = "Years, highest";

#[test]
fn each_thumb_is_a_stop_of_its_own_and_the_arrows_move_it() {
    let (mut app, set) = Panel::showing(Shows::Range);
    app.press("Right Right");
    assert_eq!(thumbs(&set), (22, 60));
    app.press("Tab Left");
    assert_eq!(thumbs(&set), (22, 59));
    app.press("PageDown");
    assert_eq!(thumbs(&set), (22, 49));
}

#[test]
fn a_thumb_never_passes_the_other() {
    let (mut app, set) = Panel::showing(Shows::Range);
    app.press("End");
    assert_eq!(thumbs(&set), (60, 60));
    app.press("Tab Home");
    assert_eq!(thumbs(&set), (60, 60));
    app.press("End");
    assert_eq!(thumbs(&set), (60, 100));
}

#[test]
fn a_gap_keeps_the_thumbs_that_far_apart() {
    let (mut app, set) = Panel::showing(Shows::Gapped);
    app.press("End");
    assert_eq!(thumbs(&set), (30, 60));
    app.press("Tab Home");
    assert_eq!(thumbs(&set), (30, 60));
}

/// The middle of the thumb named `name`, in the window.
#[test]
fn a_thumb_that_the_gap_stops_is_still_on_a_step() {
    let (mut app, set) = Panel::showing(Shows::Stepped);
    app.press("Tab");
    app.press("Left");
    assert_eq!(thumbs(&set), (20, 60), "40 is too near, and 50 is no step");
    app.press("Shift+Tab");
    app.press("End");
    assert_eq!(thumbs(&set), (20, 60), "the last step that far from 60");
}

/// The app may show a range that is narrower than the gap.
#[test]
fn thumbs_that_are_too_near_only_go_apart() {
    let (mut app, set) = Panel::showing(Shows::Gapped);
    app.run(Years::Span(20..=30));
    app.press("Tab");
    app.press("Left");
    assert_eq!(thumbs(&set), (20, 30));
    app.press("Right");
    assert_eq!(thumbs(&set), (20, 50));
}

#[test]
fn a_range_of_what_is_no_number_is_shown() {
    let nan = f64::NAN;
    for (shown, gap) in [(nan..=nan, nan), (nan..=0.5, 0.5), (0.5..=f64::INFINITY, f64::INFINITY)] {
        let view: Element<Level> =
            range_slider(shown, Level).range(0.0..=1.0).gap(gap).into_element();
        let mut window = WindowTree::new(Env::for_tests());
        window.show(&view.node);
        window.layout(Size::new(300.0, 60.0));
    }
}

fn middle(app: &mut TestApp, name: &str) -> (f64, f64) {
    let [left, top, width, height] = app.find(Role::Slider, name).place().expect("a place");
    (f64::from(left) + f64::from(width) / 2.0, f64::from(top) + f64::from(height) / 2.0)
}

#[test]
fn a_drag_of_a_thumb_moves_it_alone_and_stops_at_the_other() {
    let (mut app, set) = Panel::showing(Shows::Range);
    let from = middle(&mut app, LOW);
    app.drag_by(from, Vector::new(500.0, 0.0));
    assert_eq!(thumbs(&set), (60, 60));
}

#[test]
fn a_drag_on_the_band_moves_both_thumbs_and_keeps_its_width() {
    let (mut app, set) = Panel::showing(Shows::Range);
    let (low, high) = (middle(&mut app, LOW), middle(&mut app, HIGH));
    let between = ((low.0 + high.0) / 2.0, low.1);
    app.drag_by(between, Vector::new(-500.0, 0.0));
    assert_eq!(thumbs(&set), (0, 40));
    let (low, high) = (middle(&mut app, LOW), middle(&mut app, HIGH));
    app.drag_by(((low.0 + high.0) / 2.0, low.1), Vector::new(500.0, 0.0));
    assert_eq!(thumbs(&set), (60, 100));
}

#[test]
fn a_click_outside_the_band_takes_the_nearer_thumb_there() {
    let (mut app, set) = Panel::showing(Shows::Range);
    let (low, high) = (middle(&mut app, LOW), middle(&mut app, HIGH));
    // The thumbs are 40 apart, so a fifth of the way to the high one again is
    // 8 more.
    app.press_at((high.0 + (high.0 - low.0) / 5.0, high.1));
    app.release_at((high.0 + (high.0 - low.0) / 5.0, high.1));
    assert_eq!(thumbs(&set), (20, 68));
}

#[test]
fn the_reader_reads_each_thumb_with_the_range_the_other_leaves_it() {
    let (mut app, set) = Panel::showing(Shows::Gapped);
    let low = app.find(Role::Slider, LOW);
    assert_eq!(low.value(), "20");
    app.find(Role::Slider, HIGH).perform(Action::Increment);
    assert_eq!(thumbs(&set), (20, 61));
    app.find(Role::Slider, HIGH).perform(Action::SetValue(0.0));
    assert_eq!(thumbs(&set), (20, 50));
}

#[test]
fn a_range_slider_that_cannot_run_takes_no_focus_and_says_why() {
    let (mut app, _) = Panel::showing(Shows::Range);
    let locked = app.find(Role::Slider, "Locked years, lowest");
    assert!(!locked.is_enabled());
    assert_eq!(locked.reason(), "Not now");
    app.press("Tab Tab");
    assert!(app.find(Role::Slider, LOW).has_focus(), "the locked thumbs are no stops");
}

#[test]
fn the_field_beside_a_slider_shows_and_sets_the_same_value() {
    let (mut app, set) = Panel::showing(Shows::Field);
    let field = app.find(Role::SpinButton, "Volume");
    assert_eq!(field.value(), "50");
    app.press("Right");
    assert_eq!(app.find(Role::SpinButton, "Volume").value(), "51");
    app.press("Tab Up");
    assert_eq!(set.get().volume, 52);
}

#[test]
fn delete_and_a_double_press_on_the_thumb_go_back_to_the_mark() {
    let (mut app, set) = Panel::showing(Shows::Field);
    app.press("Delete");
    assert_eq!(set.get().volume, 40);
    app.press("Right");
    let [left, top, width, height] = app.find(Role::Slider, "Volume").place().expect("a place");
    let thumb =
        (f64::from(left) + f64::from(width) * 0.41, f64::from(top) + f64::from(height) / 2.0);
    app.press_at(thumb);
    app.release_at(thumb);
    app.press_at(thumb);
    app.release_at(thumb);
    assert_eq!(set.get().volume, 40);
}

#[test]
fn the_arrows_of_a_range_slider_follow_the_reading_direction() {
    let (mut app, set) = Panel::showing(Shows::Range);
    app.set_direction(Direction::RightToLeft);
    app.press("Left");
    assert_eq!(thumbs(&set), (21, 60));
    app.press("Right Right");
    assert_eq!(thumbs(&set), (19, 60));
}

#[test]
fn a_right_to_left_range_slider_has_its_low_thumb_at_the_right() {
    let (mut app, set) = Panel::showing(Shows::Range);
    app.set_direction(Direction::RightToLeft);
    let (low, high) = (middle(&mut app, LOW), middle(&mut app, HIGH));
    assert!(low.0 > high.0, "{low:?} is left of {high:?}");
    app.drag_by(low, Vector::new(500.0, 0.0));
    assert_eq!(thumbs(&set), (0, 60));
}

#[test]
fn range_sliders_in_their_variants() {
    let set = Rc::new(Cell::new(Set { low: 20, high: 70, volume: 60 }));
    let view: Element<Years> = col![
        range_slider(20..=70, Years::Span).range(0..=100),
        range_slider(20..=70, Years::Span)
            .range(0..=100)
            .ends(Text::verbatim("2010"), Text::verbatim("2026")),
        slider(set.get().volume, Years::Volume)
            .range(0..=100)
            .mark(40)
            .ends(Text::verbatim("Off"), Text::verbatim("Much"))
            .field(),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("range_slider", Size::new(260.0, 140.0), &view);
}
