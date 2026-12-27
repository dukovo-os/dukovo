// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sliders as a person uses them: the keys, the pointer, the screen reader
//! and the undo history, through `TestApp` where the platform's events
//! reach them and through a window tree where a test must hold the
//! pointer's path.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::golden;
use dukui_render::tiles::CallingThread;

use super::{Scale, slider};
use crate::access::{Action, Role, State};
use crate::command::{AnyCommand, float_range, in_range};
use crate::element::{Element, IntoElement};
use crate::layout::{Point, Rect, Size};
use crate::style::Token;
use crate::testing::TestApp;
use crate::widget::{Event, PointerPhase, pointer};
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env};
use crate::{Attributes, CommandState, Commands, Component, Cx, SetsValue, Text, col};

/// `slider` as an element of the gauge's commands.
fn element(slider: impl IntoElement<Gauge>) -> Element<Gauge> {
    col![slider].into_element()
}

#[derive(Clone, Debug, PartialEq)]
enum Gauge {
    Volume(f64),
    Level(u8),
    Seek(Duration),
    Muffle(f64),
    Bare(f64),
    Ranged(f64),
    /// A whole number from 0 up to, but not with, 10.
    Whole(u8),
    /// A whole number from 5 on.
    Floor(u8),
}

impl Commands for Gauge {
    fn id(&self) -> &'static str {
        match self {
            Gauge::Volume(_) => "gauge.volume",
            Gauge::Level(_) => "gauge.level",
            Gauge::Seek(_) => "gauge.seek",
            Gauge::Muffle(_) => "gauge.muffle",
            Gauge::Bare(_) => "gauge.bare",
            Gauge::Ranged(_) => "gauge.ranged",
            Gauge::Whole(_) => "gauge.whole",
            Gauge::Floor(_) => "gauge.floor",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Gauge::Volume(_) => Attributes::new().shortcuts(&["Ctrl+Up"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Gauge::Volume(_) => "Volume",
            Gauge::Level(_) => "Level",
            Gauge::Seek(_) => "Position",
            Gauge::Muffle(_) => "Muffle",
            Gauge::Bare(_) => "Bare",
            Gauge::Ranged(_) => "Ranged",
            Gauge::Whole(_) => "Whole",
            Gauge::Floor(_) => "Floor",
        }))
    }

    fn same_but_value(&self, other: &Gauge) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    fn value_range(&self) -> Option<std::ops::RangeInclusive<f64>> {
        match self {
            Gauge::Ranged(_) => Some(10.0..=20.0),
            Gauge::Whole(_) => Some(float_range::<u8>(0..10)),
            Gauge::Floor(_) => Some(float_range::<u8>(5..)),
            _ => None,
        }
    }

    fn in_range(&self) -> bool {
        match self {
            Gauge::Whole(value) => in_range(value, 0..10),
            Gauge::Floor(value) => in_range(value, 5..),
            _ => true,
        }
    }
}

impl SetsValue<f64> for Gauge {
    fn with_value(self, value: f64) -> Gauge {
        match self {
            Gauge::Volume(_) => Gauge::Volume(value),
            Gauge::Muffle(_) => Gauge::Muffle(value),
            Gauge::Bare(_) => Gauge::Bare(value),
            Gauge::Ranged(_) => Gauge::Ranged(value),
            other => panic!("{other:?} has no float value"),
        }
    }
}

impl SetsValue<u8> for Gauge {
    fn with_value(self, value: u8) -> Gauge {
        match self {
            Gauge::Level(_) => Gauge::Level(value),
            Gauge::Whole(_) => Gauge::Whole(value),
            Gauge::Floor(_) => Gauge::Floor(value),
            other => panic!("{other:?} has no whole value"),
        }
    }
}

impl SetsValue<Duration> for Gauge {
    fn with_value(self, value: Duration) -> Gauge {
        match self {
            Gauge::Seek(_) => Gauge::Seek(value),
            other => panic!("{other:?} has no duration value"),
        }
    }
}

/// Which slider a `Mixer` shows.
#[derive(Clone, Copy)]
enum Shape {
    /// The volume from 0 to 200: a key moves 2, a page 20.
    Volume,
    /// The volume in steps of 5.
    Stepped,
    /// A level from 0 to 10 in whole numbers.
    Level,
    /// A position in a track of four minutes.
    Seek,
    /// A slider whose command cannot run.
    Muffled,
    /// The volume in steps of 2 from 0 to 200, whose page is five steps,
    /// with a mark at 75 and words at its ends.
    Marked,
    /// The same with a track that the app draws.
    Drawn,
    /// The same with its value after the track.
    Numbered,
}

struct Mixer {
    shape: Shape,
    volume: f64,
    level: u8,
    seek: Duration,
}

impl Mixer {
    fn new(shape: Shape) -> Mixer {
        Mixer { shape, volume: 50.0, level: 4, seek: Duration::from_secs(150) }
    }
}

impl Component for Mixer {
    type Command = Gauge;

    fn view(&self) -> Element<Gauge> {
        let shown: Element<Gauge> = match self.shape {
            Shape::Volume => slider(self.volume, Gauge::Volume).range(0.0..=200.0).into_element(),
            Shape::Stepped => {
                slider(self.volume, Gauge::Volume).range(0.0..=200.0).step(5.0).into_element()
            }
            Shape::Level => slider(self.level, Gauge::Level).range(0..=10).into_element(),
            Shape::Seek => slider(self.seek, Gauge::Seek)
                .range(Duration::ZERO..=Duration::from_secs(240))
                .into_element(),
            Shape::Muffled => slider(self.volume, Gauge::Muffle).range(0.0..=10.0).into_element(),
            Shape::Marked => marked(self.volume).into_element(),
            Shape::Drawn => drawn(self.volume).into_element(),
            Shape::Numbered => marked(self.volume).value_shown().into_element(),
        };
        col![shown].into_element()
    }

    fn run(&mut self, command: Gauge, cx: &mut Cx<Mixer>) {
        match command {
            Gauge::Volume(volume) => {
                cx.undo(Gauge::Volume(self.volume));
                self.volume = volume;
            }
            Gauge::Level(level) => {
                cx.undo(Gauge::Level(self.level));
                self.level = level;
            }
            Gauge::Seek(seek) => {
                cx.undo(Gauge::Seek(self.seek));
                self.seek = seek;
            }
            Gauge::Muffle(_)
            | Gauge::Bare(_)
            | Gauge::Ranged(_)
            | Gauge::Whole(_)
            | Gauge::Floor(_) => {
                unreachable!("no view of the mixer sends it")
            }
        }
    }

    fn command_state(&self, command: &Gauge) -> CommandState {
        match command {
            Gauge::Muffle(_) => CommandState::unavailable(Text::verbatim("The mixer is muted")),
            _ => CommandState::available(),
        }
    }
}

/// A slider at `volume` with all that a view can add to one.
fn marked(volume: f64) -> super::Slider<Gauge, Gauge, f64> {
    slider(volume, Gauge::Volume)
        .range(0.0..=200.0)
        .step(2.0)
        .page(10.0)
        .mark(75.0)
        .ends(Text::verbatim("Quiet"), Text::verbatim("Loud"))
        .said(|volume| {
            let words = if volume == 75.0 { "as built" } else { "changed" };
            Text::data(&format!("{volume}, {words}"))
        })
}

/// The same with a track in two colors, which change at its mark.
fn drawn(volume: f64) -> super::Slider<Gauge, Gauge, f64> {
    marked(volume).track_drawn(&(), |painter, cx| {
        let size = cx.size();
        let marked = size.width * 75.0 / 200.0;
        let (from, to) =
            if cx.right_to_left() { (size.width - marked, size.width) } else { (0.0, marked) };
        let part = |from: f64, to: f64| {
            Rect::new(Point::new(from, size.height / 2.0 - 3.0), Size::new(to - from, 6.0))
        };
        painter.fill(&part(0.0, size.width), cx.color(Token::Muted));
        painter.fill(&part(from, to), cx.color(Token::Accent));
    })
}

/// The value the reader gives the slider named `name`.
fn value(app: &mut TestApp, name: &str) -> String {
    app.find(Role::Slider, name).value()
}

/// Shows `shape` with the slider focused, as Tab brings the person to it.
fn focused(shape: Shape) -> TestApp {
    let mut app = TestApp::showing(Mixer::new(shape));
    app.press("Tab");
    app
}

#[test]
fn a_key_moves_the_value_by_one_hundredth_of_the_range() {
    let mut app = focused(Shape::Volume);
    app.press("Right");
    assert_eq!(value(&mut app, "Volume"), "52");
    app.press("Up");
    assert_eq!(value(&mut app, "Volume"), "54");
    app.press("Left");
    app.press("Down");
    assert_eq!(value(&mut app, "Volume"), "50");
}

#[test]
fn page_up_and_page_down_move_by_a_tenth_of_the_range() {
    let mut app = focused(Shape::Volume);
    app.press("PageUp");
    assert_eq!(value(&mut app, "Volume"), "70");
    app.press("PageDown");
    app.press("PageDown");
    assert_eq!(value(&mut app, "Volume"), "30");
}

#[test]
fn home_and_end_go_to_the_ends_and_a_key_past_an_end_stays_there() {
    let mut app = focused(Shape::Volume);
    app.press("End");
    assert_eq!(value(&mut app, "Volume"), "200");
    app.press("Right");
    app.press("PageUp");
    assert_eq!(value(&mut app, "Volume"), "200");
    app.press("Home");
    assert_eq!(value(&mut app, "Volume"), "0");
    app.press("Left");
    assert_eq!(value(&mut app, "Volume"), "0");
}

#[test]
fn a_step_of_the_view_replaces_the_hundredth_and_the_pages_are_whole_steps() {
    let mut app = focused(Shape::Stepped);
    app.press("Right");
    assert_eq!(value(&mut app, "Volume"), "55");
    app.press("PageUp");
    assert_eq!(value(&mut app, "Volume"), "75");
}

#[test]
fn the_arrow_keys_follow_the_reading_direction() {
    let mut app = TestApp::showing(Mixer::new(Shape::Volume));
    app.set_direction(crate::testing::Direction::RightToLeft);
    app.press("Tab");
    app.press("Left");
    assert_eq!(
        value(&mut app, "Volume"),
        "52",
        "left is forward where the language reads right to left"
    );
    app.press("Right");
    app.press("Right");
    assert_eq!(value(&mut app, "Volume"), "48");
    app.press("Up");
    assert_eq!(value(&mut app, "Volume"), "50", "up is forward in either direction");
}

#[test]
fn a_whole_number_slider_moves_by_whole_numbers_whatever_the_range() {
    let mut app = focused(Shape::Level);
    app.press("Right");
    assert_eq!(value(&mut app, "Level"), "5", "a hundredth of ten is less than one");
    app.press("PageUp");
    assert_eq!(value(&mut app, "Level"), "6", "and so is a tenth");
}

#[test]
fn a_key_with_control_held_is_left_for_the_shortcuts() {
    let mut app = focused(Shape::Volume);
    app.press("Ctrl+Right");
    assert_eq!(value(&mut app, "Volume"), "50");
}

#[test]
fn a_run_of_key_presses_is_one_undo_step() {
    let mut app = focused(Shape::Volume);
    for _ in 0..3 {
        app.press("Right");
    }
    assert_eq!(value(&mut app, "Volume"), "56");
    assert_eq!(app.undo_names().len(), 1);
    app.press("Ctrl+Z");
    assert_eq!(value(&mut app, "Volume"), "50");
}

#[test]
fn the_reader_gets_the_value_in_the_formats_of_the_person() {
    let mut app = focused(Shape::Volume);
    app.press("End");
    assert_eq!(value(&mut app, "Volume"), "200");
    app.set_languages(&["en-US"], "ar-EG");
    assert_eq!(value(&mut app, "Volume"), "٢٠٠");
}

#[test]
fn a_duration_is_read_as_the_time_it_is() {
    let mut app = focused(Shape::Seek);
    assert_eq!(value(&mut app, "Position"), "2 minutes 30 seconds");
    app.press("Right");
    assert_eq!(value(&mut app, "Position"), "2 minutes 32 seconds");
}

#[test]
fn the_reader_may_increment_decrement_and_set_the_value() {
    let mut app = TestApp::showing(Mixer::new(Shape::Volume));
    app.find(Role::Slider, "Volume").perform(Action::Increment);
    assert_eq!(value(&mut app, "Volume"), "52");
    app.find(Role::Slider, "Volume").perform(Action::Decrement);
    app.find(Role::Slider, "Volume").perform(Action::Decrement);
    assert_eq!(value(&mut app, "Volume"), "48");
    app.find(Role::Slider, "Volume").perform(Action::SetValue(120.0));
    assert_eq!(value(&mut app, "Volume"), "120");
    app.find(Role::Slider, "Volume").perform(Action::SetValue(900.0));
    assert_eq!(value(&mut app, "Volume"), "200", "a value past the range stops at its end");
}

#[test]
fn a_value_the_reader_sets_snaps_to_the_step() {
    let mut app = TestApp::showing(Mixer::new(Shape::Stepped));
    app.find(Role::Slider, "Volume").perform(Action::SetValue(103.0));
    assert_eq!(value(&mut app, "Volume"), "105");
}

#[test]
fn a_slider_whose_command_cannot_run_takes_no_key() {
    let mut app = TestApp::showing(Mixer::new(Shape::Muffled));
    app.press("Tab");
    assert!(!app.find(Role::Slider, "Muffle").is_enabled());
    app.press("Right");
    assert_eq!(value(&mut app, "Muffle"), "50");
    assert!(app.undo_names().is_empty());
}

// The pointer, in a window tree so that a drag can leave the slider.

/// A window with a volume slider from 0 to 100 at `volume`.
fn shown(volume: f64) -> WindowTree {
    let view = element(slider(volume, Gauge::Volume).range(0.0..=100.0));
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(300.0, 100.0));
    window
}

fn place(window: &WindowTree) -> Rect {
    window.node(&[0]).expect("the slider is the column's first child").place
}

/// The middle of the thumb of a slider that is `fraction` of the way along
/// `place`, which is 182 wide.
fn thumb_at(place: Rect, fraction: f64) -> Point {
    Point::new(place.left() + 6.5 + fraction * (place.width() - 13.0), place.center().y)
}

/// The volumes the events sent, and whether each was sent as an edit.
fn sent(dispatched: &crate::window_tree::Dispatched) -> Vec<(f64, bool)> {
    dispatched
        .sent
        .iter()
        .map(|(_, act)| {
            let Some(Gauge::Volume(volume)) = act.command.as_any().downcast_ref::<Gauge>() else {
                panic!("the slider sent {:?}", act.command)
            };
            (*volume, act.edit)
        })
        .collect()
}

fn near(volume: f64, expected: f64) -> bool {
    (volume - expected).abs() < 1e-9
}

/// Sends `event` to the slider as the host does while a button is held:
/// wherever the pointer is.
fn held(window: &mut WindowTree, event: &Event) -> Vec<(f64, bool)> {
    sent(&window.deliver(&[vec![0]], event))
}

#[test]
fn a_slider_given_no_number_stands_at_the_start_of_its_range() {
    let mut window = shown(f64::NAN);
    let at = thumb_at(place(&window), 0.0);
    assert!(sent(&window.event(&pointer(PointerPhase::Down, at))).is_empty());
    let to = thumb_at(place(&window), 0.5);
    assert!(near(held(&mut window, &pointer(PointerPhase::Move, to))[0].0, 50.0));
}

#[test]
fn a_drag_sends_nothing_once_the_command_cannot_run() {
    let mut window = shown(20.0);
    let place = place(&window);
    window.event(&pointer(PointerPhase::Down, thumb_at(place, 0.2)));
    window.set_command_states(Rc::new(|_| {
        CommandState::unavailable(Text::verbatim("The mixer is muted"))
    }));
    window.show(&element(slider(20.0, Gauge::Volume).range(0.0..=100.0)).node);
    assert!(held(&mut window, &pointer(PointerPhase::Move, thumb_at(place, 0.9))).is_empty());
}

#[test]
fn a_click_on_the_track_puts_the_thumb_there_as_an_edit() {
    let mut window = shown(20.0);
    let at = thumb_at(place(&window), 0.5);
    let down = window.event(&pointer(PointerPhase::Down, at));
    let sent = sent(&down);
    assert_eq!(sent.len(), 1);
    assert!(near(sent[0].0, 50.0), "{sent:?}");
    assert!(sent[0].1, "a drag's steps merge as edits do");
}

#[test]
fn a_press_on_the_thumb_sends_nothing_and_a_drag_keeps_the_grip() {
    let mut window = shown(20.0);
    let place = place(&window);
    let grip = Point::new(thumb_at(place, 0.2).x + 3.0, place.center().y);
    assert!(sent(&window.event(&pointer(PointerPhase::Down, grip))).is_empty());
    let to = Point::new(grip.x + 0.5 * (place.width() - 13.0), grip.y);
    let moved = held(&mut window, &pointer(PointerPhase::Move, to));
    assert_eq!(moved.len(), 1);
    assert!(near(moved[0].0, 70.0), "the thumb moved by the pointer's distance: {moved:?}");
}

#[test]
fn a_drag_goes_on_when_the_pointer_leaves_the_slider_and_stops_at_the_ends() {
    let mut window = shown(20.0);
    let place = place(&window);
    window.event(&pointer(PointerPhase::Down, thumb_at(place, 0.2)));
    let far = Point::new(place.right() + 400.0, place.bottom() + 90.0);
    assert_eq!(held(&mut window, &pointer(PointerPhase::Move, far)), [(100.0, true)]);
    let before = Point::new(place.left() - 400.0, far.y);
    assert_eq!(held(&mut window, &pointer(PointerPhase::Move, before)), [(0.0, true)]);
}

#[test]
fn a_released_button_ends_the_drag() {
    let mut window = shown(20.0);
    let place = place(&window);
    window.event(&pointer(PointerPhase::Down, thumb_at(place, 0.2)));
    held(&mut window, &pointer(PointerPhase::Up, thumb_at(place, 0.2)));
    assert!(held(&mut window, &pointer(PointerPhase::Move, thumb_at(place, 0.9))).is_empty());
}

#[test]
fn a_contact_the_system_takes_back_ends_the_drag_and_sends_nothing() {
    let mut window = shown(20.0);
    let place = place(&window);
    window.event(&pointer(PointerPhase::Down, thumb_at(place, 0.2)));
    assert!(held(&mut window, &pointer(PointerPhase::Cancel, thumb_at(place, 0.5))).is_empty());
    assert!(held(&mut window, &pointer(PointerPhase::Move, thumb_at(place, 0.9))).is_empty());
}

#[test]
fn moving_over_a_slider_without_a_button_changes_nothing() {
    let mut window = shown(20.0);
    let place = place(&window);
    assert!(sent(&window.event(&pointer(PointerPhase::Move, thumb_at(place, 0.7)))).is_empty());
}

#[test]
fn a_right_to_left_slider_has_its_start_at_the_right() {
    let view = element(slider(20.0, Gauge::Volume).range(0.0..=100.0));
    let mut env = Env::for_tests();
    env.direction = Direction::RightToLeft;
    let mut window = WindowTree::new(env);
    window.show(&view.node);
    window.layout(Size::new(300.0, 100.0));
    let place = window.node(&[0]).unwrap().place;
    let at = Point::new(place.left() + 6.5 + 0.25 * (place.width() - 13.0), place.center().y);
    let clicked = sent(&window.event(&pointer(PointerPhase::Down, at)));
    assert!(
        near(clicked[0].0, 75.0),
        "a quarter from the left is three quarters along: {clicked:?}"
    );
}

#[test]
fn a_slider_that_cannot_act_ignores_the_pointer() {
    let view = element(slider(2.0, Gauge::Muffle).range(0.0..=10.0));
    let mut env = Env::for_tests();
    env.set_command_states(std::rc::Rc::new(|_: &dyn AnyCommand| {
        CommandState::unavailable(Text::verbatim("The mixer is muted"))
    }));
    let mut window = WindowTree::new(env);
    window.show(&view.node);
    window.layout(Size::new(300.0, 100.0));
    let place = window.node(&[0]).unwrap().place;
    let down = window.event(&pointer(PointerPhase::Down, thumb_at(place, 0.8)));
    assert!(down.sent.is_empty());
}

// What is drawn.

/// The pixels of `window`, `width` by `height`, four bytes each.
fn pixels(window: &mut WindowTree, width: u16, height: u16) -> Vec<u8> {
    let scene = window.paint();
    golden::draw(
        &scene,
        f64::from(width),
        f64::from(height),
        &golden::scalar_renderer(),
        &CallingThread,
    )
    .data
}

/// Whether the pixel at `x` of the row `y` is a blue, as the fill is, and
/// not a gray, as the track and the ground are.
fn is_blue(data: &[u8], width: u16, x: u16, y: u16) -> bool {
    let at = (usize::from(y) * usize::from(width) + usize::from(x)) * 4;
    data[at + 2] > data[at].saturating_add(40)
}

#[test]
fn the_track_is_filled_from_its_start_to_the_thumb() {
    let mut window = shown(50.0);
    let data = pixels(&mut window, 200, 30);
    let middle = (place(&window).height() / 2.0) as u16;
    assert!(is_blue(&data, 200, 30, middle), "before the thumb");
    assert!(!is_blue(&data, 200, 160, middle), "after the thumb");
}

#[test]
fn the_fill_starts_at_the_right_in_a_right_to_left_window() {
    let view = element(slider(50.0, Gauge::Volume).range(0.0..=100.0));
    let mut env = Env::for_tests();
    env.direction = Direction::RightToLeft;
    let mut window = WindowTree::new(env);
    window.show(&view.node);
    window.layout(Size::new(200.0, 30.0));
    let data = pixels(&mut window, 200, 30);
    let place = window.node(&[0]).unwrap().place;
    let middle = (place.height() / 2.0) as u16;
    let (left, right) = (place.left() as u16 + 30, place.right() as u16 - 30);
    assert!(is_blue(&data, 200, right, middle));
    assert!(!is_blue(&data, 200, left, middle));
}

/// A slider at `value` with its value after the track, "40, as built" at the
/// mark.
fn numbered(value: f64) -> super::Slider<Gauge, Gauge, f64> {
    let said = |value: f64| {
        Text::data(&if value == 40.0 { "40, as built".to_owned() } else { format!("{value}") })
    };
    slider(value, Gauge::Volume).range(0.0..=100.0).mark(40.0).said(said).value_shown()
}

#[test]
fn the_track_is_beside_the_value_in_a_right_to_left_window() {
    let mut env = Env::for_tests();
    env.direction = Direction::RightToLeft;
    let mut window = WindowTree::new(env);
    window.show(&element(numbered(50.0)).node);
    window.layout(Size::new(300.0, 30.0));
    let data = pixels(&mut window, 300, 30);
    let place = window.node(&[0]).unwrap().place;
    let middle = (place.height() / 2.0) as u16;
    assert!(is_blue(&data, 300, place.right() as u16 - 8, middle), "the track starts at the right");
}

// What the reader is given.

fn reader_node(window: &mut WindowTree) -> crate::access::Node {
    window.access_nodes().into_iter().next().expect("the slider has a node").node.as_ref().clone()
}

#[test]
fn the_reader_gets_a_slider_named_by_the_command_with_its_value_range_and_actions() {
    let mut window = shown(20.0);
    let node = reader_node(&mut window);
    assert_eq!(node.role(), Some(Role::Slider));
    assert_eq!(node.name(), Some(&Text::verbatim("Volume")));
    assert_eq!(node.value(), Some((20.0, 0.0..=100.0)));
    assert_eq!(node.value_text(), Some(&crate::format::number(20.0)));
    assert_eq!(node.shortcut(), Some("Control+Up"));
    assert_eq!(node.actions(), [Action::Increment, Action::Decrement, Action::SetValue(20.0)]);
}

#[test]
fn a_disabled_slider_says_why_and_offers_no_action() {
    let view = element(slider(2.0, Gauge::Muffle).range(0.0..=10.0));
    let mut env = Env::for_tests();
    env.set_command_states(std::rc::Rc::new(|_: &dyn AnyCommand| {
        CommandState::unavailable(Text::verbatim("The mixer is muted"))
    }));
    let mut window = WindowTree::new(env);
    window.show(&view.node);
    window.layout(Size::new(300.0, 100.0));
    let node = reader_node(&mut window);
    assert!(node.has_state(State::Disabled));
    assert_eq!(node.disabled_reason(), Some(&Text::verbatim("The mixer is muted")));
    assert!(node.actions().is_empty());
}

// The scale.

#[test]
fn a_hundredth_for_a_key_and_a_tenth_for_a_page_unless_the_type_holds_less() {
    let scale = Scale::new(0.0, 200.0, None, 0.0);
    assert_eq!((scale.small, scale.page), (2.0, 20.0));
    let whole = Scale::new(0.0, 10.0, None, 1.0);
    assert_eq!((whole.small, whole.page), (1.0, 1.0));
    let stepped = Scale::new(0.0, 200.0, Some(5.0), 0.0);
    assert_eq!((stepped.small, stepped.page), (5.0, 20.0));
    let coarse = Scale::new(0.0, 100.0, Some(30.0), 0.0);
    assert_eq!(coarse.page, 30.0, "a page is never less than a step");
}

#[test]
fn settling_snaps_to_the_grid_from_the_start_of_the_range_and_stays_within_it() {
    let scale = Scale::new(2.0, 22.0, Some(5.0), 0.0);
    assert_eq!(scale.settle(10.0), 12.0);
    assert_eq!(scale.settle(-40.0), 2.0);
    assert_eq!(scale.settle(900.0), 22.0);
    assert_eq!(Scale::new(0.0, 1.0, None, 0.0).settle(0.123), 0.123, "no step, no grid");
}

#[test]
fn a_range_of_one_place_has_the_thumb_at_the_start() {
    let scale = Scale::new(3.0, 3.0, None, 0.0);
    assert_eq!(scale.fraction(3.0), 0.0);
    assert_eq!(scale.moved(3.0, 1.0, false), 3.0);
}

// What `make`, the range and the step must be.

#[test]
fn a_slider_without_a_range_takes_the_command_s() {
    let view = element(slider(12.0, Gauge::Ranged));
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(300.0, 100.0));
    let place = window.node(&[0]).unwrap().place;
    let down = window.event(&pointer(PointerPhase::Down, thumb_at(place, 1.0)));
    let (_, act) = down.sent.first().expect("the press sent a command");
    assert_eq!(act.command.as_any().downcast_ref::<Gauge>(), Some(&Gauge::Ranged(20.0)));
}

#[test]
#[should_panic(expected = "the slider for Bare(3.0) has no range")]
fn a_slider_with_no_range_anywhere_is_a_bug() {
    let _ = element(slider(3.0, Gauge::Bare));
}

#[test]
#[should_panic(expected = "spans 5 to 1, which is no range")]
fn a_range_that_ends_before_it_starts_is_a_bug() {
    let _ = element(slider(3.0, Gauge::Bare).range(5.0..=1.0));
}

#[test]
#[should_panic(expected = "has the step 0, which is no length")]
fn a_step_that_is_no_length_is_a_bug() {
    let _ = element(slider(3.0, Gauge::Bare).range(0.0..=9.0).step(0.0));
}

#[test]
#[should_panic(expected = "does more than place its argument in the command's value field")]
fn a_make_that_does_more_than_place_its_value_is_a_bug() {
    let _ = slider::<Gauge, Gauge, f64>(3.0, |volume| {
        if volume > 3.5 { Gauge::Bare(volume) } else { Gauge::Volume(volume) }
    });
}

struct Dials {
    whole: u8,
    floor: u8,
}

impl Component for Dials {
    type Command = Gauge;

    fn view(&self) -> Element<Gauge> {
        col![slider(self.whole, Gauge::Whole), slider(self.floor, Gauge::Floor)].into_element()
    }

    fn run(&mut self, command: Gauge, _cx: &mut Cx<Dials>) {
        match command {
            Gauge::Whole(value) => self.whole = value,
            Gauge::Floor(value) => self.floor = value,
            other => unreachable!("{other:?} is no dial"),
        }
    }
}

#[test]
fn a_slider_for_a_range_that_leaves_its_end_out_ends_on_the_last_value_inside_it() {
    let mut app = TestApp::showing(Dials { whole: 4, floor: 6 });
    app.press("End");
    assert_eq!(value(&mut app, "Whole"), "9", "the end is a value the command accepts");
    app.press("Home");
    assert_eq!(value(&mut app, "Whole"), "0");
}

#[test]
fn a_slider_for_an_open_ended_range_spans_to_the_end_of_the_type() {
    let mut app = TestApp::showing(Dials { whole: 4, floor: 6 });
    app.press("Tab");
    app.press("End");
    assert_eq!(value(&mut app, "Floor"), "255");
    app.press("Home");
    assert_eq!(value(&mut app, "Floor"), "5");
}

// The value's tip.

/// What the one surface a window shows says: its kind's name and, for a
/// value tip, the words it shows.
fn the_tip(window: &WindowTree) -> Option<(crate::widget::SurfaceKind, crate::Text)> {
    let declared = window.surfaces();
    assert!(declared.len() <= 1, "a slider shows one tip at most");
    let declared = declared.into_iter().next()?;
    let crate::element::Kind::Widget(kind) = &declared.surface.content.kind else { return None };
    let any: &dyn std::any::Any = &**kind;
    let tip = any.downcast_ref::<crate::controls::tip::Tip>()?;
    Some((declared.surface.kind, tip.words.clone()))
}

#[test]
fn a_drag_shows_the_value_over_the_thumb_in_the_sliders_format() {
    let mut window = shown(20.0);
    assert!(the_tip(&window).is_none(), "no tip at rest");
    let place = place(&window);
    window.event(&pointer(PointerPhase::Down, thumb_at(place, 0.2)));
    assert!(the_tip(&window).is_none(), "a press that moves nothing shows none");
    held(&mut window, &pointer(PointerPhase::Move, thumb_at(place, 0.7)));
    let (kind, words) = the_tip(&window).expect("the tip shows while the thumb is dragged");
    assert_eq!(words, crate::format::number(70.0));
    let crate::widget::SurfaceKind::Popup {
        anchor: Some(thumb), grab, pointer: takes_pointer, ..
    } = kind
    else {
        panic!("the tip is a popup against the thumb: {kind:?}")
    };
    assert!(!grab && !takes_pointer, "a tip takes neither the keyboard nor the pointer");
    let expected = thumb_at(place, 0.7).x - place.left();
    assert!((thumb.center().x - expected).abs() < 1.0, "over the thumb: {thumb:?}");
    held(&mut window, &pointer(PointerPhase::Move, thumb_at(place, 0.5)));
    let (_, words) = the_tip(&window).expect("still showing");
    assert_eq!(words, crate::format::number(50.0), "it follows the thumb");
}

#[test]
fn a_click_on_the_track_shows_the_tip_for_where_the_thumb_went() {
    let mut window = shown(20.0);
    let at = thumb_at(place(&window), 0.5);
    window.event(&pointer(PointerPhase::Down, at));
    let (_, words) = the_tip(&window).expect("the tip shows");
    assert_eq!(words, crate::format::number(50.0));
}

#[test]
fn the_tip_goes_when_its_time_is_due_a_second_after_the_last_change() {
    let mut window = shown(20.0);
    window.set_time(Duration::from_millis(300));
    window.event(&pointer(PointerPhase::Down, thumb_at(place(&window), 0.5)));
    assert_eq!(window.widgets_due(), Some(Duration::from_millis(1_300)));
    assert!(!window.tick_widgets(Duration::from_millis(1_299)), "not yet");
    assert!(the_tip(&window).is_some());
    assert!(window.tick_widgets(Duration::from_millis(1_300)));
    assert!(the_tip(&window).is_none());
    assert_eq!(window.widgets_due(), None);
}

#[test]
fn a_key_shows_the_tip_and_each_change_starts_the_second_again() {
    let mut app = focused(Shape::Volume);
    assert!(app.surfaces().is_empty());
    app.press("Right");
    assert_eq!(app.surfaces().len(), 1);
    app.advance(Duration::from_millis(900));
    app.press("Right");
    app.advance(Duration::from_millis(900));
    assert_eq!(app.surfaces().len(), 1, "the second began again with the last change");
    app.advance(Duration::from_millis(200));
    assert!(app.surfaces().is_empty(), "gone a second after the last change");
    assert_eq!(value(&mut app, "Volume"), "54");
}

#[test]
fn a_key_that_changes_nothing_shows_no_tip() {
    let mut app = focused(Shape::Volume);
    app.press("Home");
    app.advance(Duration::from_millis(1_100));
    assert!(app.surfaces().is_empty());
    app.press("Left");
    assert!(app.surfaces().is_empty(), "the thumb is at the start already");
}

#[test]
fn what_the_reader_does_shows_no_tip() {
    let mut app = TestApp::showing(Mixer::new(Shape::Volume));
    app.find(Role::Slider, "Volume").perform(Action::Increment);
    app.find(Role::Slider, "Volume").perform(Action::SetValue(120.0));
    assert_eq!(value(&mut app, "Volume"), "120");
    assert!(app.surfaces().is_empty());
}

#[test]
fn the_tip_adds_nothing_for_the_reader_to_read() {
    let mut app = focused(Shape::Volume);
    app.press("Right");
    assert_eq!(app.surfaces().len(), 1);
    let id = app.find(Role::Slider, "Volume").id();
    let tree = app.tree();
    let tooltips = tree.order().into_iter().filter_map(|id| tree.node(id));
    assert_eq!(tooltips.filter(|node| node.role == reading::tree::Role::Tooltip).count(), 0);
    let node = tree.node(id).expect("the slider is read");
    assert!(node.relations.described_by.is_empty(), "the value is read, not described");
    assert_eq!(value(&mut app, "Volume"), "52");
}

#[test]
fn a_disabled_slider_shows_no_tip() {
    let mut app = TestApp::showing(Mixer::new(Shape::Muffled));
    app.press("Tab");
    app.press("Right");
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_duration_sliders_tip_says_the_time_as_the_reader_does() {
    let mut app = focused(Shape::Seek);
    app.press("Right");
    assert_eq!(app.surfaces().len(), 1);
    assert_eq!(value(&mut app, "Position"), "2 minutes 32 seconds");
}

#[test]
fn golden_images_of_a_slider_with_its_tip() {
    let mut app = focused(Shape::Volume);
    app.resize(240, 90);
    app.press("PageUp");
    app.snapshot_in("slider-tip", crate::testing::Variants::ALL);
}

#[test]
fn a_page_of_the_view_replaces_the_tenth_of_the_range() {
    let mut app = focused(Shape::Marked);
    app.press("PageUp");
    assert_eq!(value(&mut app, "Volume"), "60, changed");
    app.press("PageDown");
    app.press("Down");
    assert_eq!(value(&mut app, "Volume"), "48, changed");
}

/// A window with the slider of `marked` at 50, and the middle of its thumb
/// at a value, of a track that has the words' room at both ends.
fn marked_window() -> (WindowTree, impl Fn(f64) -> Point) {
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&element(marked(50.0)).node);
    window.layout(Size::new(400.0, 100.0));
    let place = place(&window);
    let track = Rect::new(
        Point::new(place.left() + 52.0, place.top()),
        Size::new(place.width() - 104.0, place.height()),
    );
    (window, move |value| thumb_at(track, value / 200.0))
}

#[test]
fn a_thumb_dragged_near_the_mark_catches_on_it_and_goes_on_past_it() {
    let (mut window, at) = marked_window();
    window.event(&pointer(PointerPhase::Down, at(50.0)));
    let near_it = at(75.0) + dukui_render::geometry::Vector::new(3.0, 0.0);
    assert_eq!(held(&mut window, &pointer(PointerPhase::Move, near_it)), [(75.0, true)]);
    assert_eq!(held(&mut window, &pointer(PointerPhase::Move, at(90.0))), [(90.0, true)]);
}

#[test]
fn a_mark_outside_the_range_is_none() {
    let slider: super::Slider<Gauge, _, _> =
        slider(5.0, Gauge::Volume).range(0.0..=10.0).mark(11.0);
    assert_eq!(slider.spanned().mark, None);
}

#[test]
fn a_value_after_the_track_takes_room_that_stays_the_same_as_it_changes() {
    let pressed_from = |value: f64| {
        let mut window = WindowTree::new(Env::for_tests());
        let percent = |value: f64| Text::data(&format!("{value}%"));
        let shown = slider::<Gauge, _, _>(value, Gauge::Volume).range(0.0..=100.0).said(percent);
        window.show(&element(shown.value_shown()).node);
        window.layout(Size::new(300.0, 100.0));
        let middle = place(&window).center();
        sent(&window.event(&pointer(PointerPhase::Down, middle)))[0].0
    };
    // A press at one place gives one value, though "5%" is narrower than
    // "100%", and the middle of the widget is past the middle of the track.
    assert!(near(pressed_from(5.0), pressed_from(100.0)));
    assert!(pressed_from(5.0) > 55.0);
}

#[test]
fn the_words_of_the_mark_move_nothing_as_the_thumb_reaches_it() {
    let pressed_from = |value: f64| {
        let mut window = WindowTree::new(Env::for_tests());
        window.show(&element(numbered(value)).node);
        window.layout(Size::new(300.0, 100.0));
        let middle = place(&window).center();
        sent(&window.event(&pointer(PointerPhase::Down, middle)))[0].0
    };
    assert!(near(pressed_from(5.0), pressed_from(40.0)));
}

#[test]
fn a_slider_that_starts_to_show_its_value_makes_room_for_it() {
    let mut window = WindowTree::new(Env::for_tests());
    let plain = || slider::<Gauge, _, _>(20.0, Gauge::Volume).range(0.0..=100.0);
    window.show(&element(plain()).node);
    window.layout(Size::new(300.0, 100.0));
    window.show(&element(plain().value_shown()).node);
    window.layout(Size::new(300.0, 100.0));
    let middle = place(&window).center();
    let went_to = sent(&window.event(&pointer(PointerPhase::Down, middle)))[0].0;
    assert!(went_to > 52.0, "{went_to}");
}

#[cfg(feature = "testing")]
#[test]
fn a_slider_with_its_value_after_the_track_in_its_variants() {
    let mut app = TestApp::showing(Mixer::new(Shape::Numbered));
    app.resize(460, 60);
    app.snapshot_in("slider-value", crate::testing::Variants::ALL);
}

#[cfg(feature = "testing")]
#[test]
fn a_slider_with_a_mark_and_words_in_its_variants() {
    let mut app = TestApp::showing(Mixer::new(Shape::Marked));
    app.resize(360, 60);
    app.snapshot_in("slider-mark", crate::testing::Variants::ALL);
}

#[test]
fn a_drawn_track_spans_the_way_of_the_thumbs_middle() {
    let seen = Rc::new(Cell::new(Size::default()));
    let mut window = WindowTree::new(Env::for_tests());
    let slider = slider::<Gauge, _, _>(0.0, Gauge::Volume).range(0.0..=100.0);
    let width = Rc::clone(&seen);
    let slider = slider.track_drawn(&(), move |_, cx| width.set(cx.size()));
    window.show(&element(slider).node);
    window.layout(Size::new(300.0, 30.0));
    let _ = pixels(&mut window, 300, 30);
    let place = place(&window);
    assert_eq!(seen.get(), Size::new(place.width() - super::THUMB, place.height()));
}

#[cfg(feature = "testing")]
#[test]
fn a_slider_with_a_drawn_track_in_its_variants() {
    let mut app = TestApp::showing(Mixer::new(Shape::Drawn));
    app.resize(360, 60);
    app.snapshot_in("slider-drawn", crate::testing::Variants::ALL);
}
