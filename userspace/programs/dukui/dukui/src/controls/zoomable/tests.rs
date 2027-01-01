// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `zoomable`: each way to zoom and to move, where it ends, and what
//! the screen reader hears.

use std::time::Duration;

use super::{View, zoomable};
use crate::access::{Action, Role};
use crate::command::SetsValue;
use crate::element::{Element, IntoElement};
use crate::image::{Alpha, Image, ImageSource};
use crate::layout::{Point, Size, Transform, Vector};
use crate::style::Scheme;
use crate::testing::{Direction, Modifiers, TestApp, Variants};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Standard, Text, button, col, image, stack,
    text,
};

#[derive(Clone, Debug, PartialEq)]
enum Look {
    Zoom(Transform),
    Press,
}

impl Commands for Look {
    fn id(&self) -> &'static str {
        match self {
            Look::Zoom(_) => "look.zoom",
            Look::Press => "look.press",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Look::Zoom(_) => "Picture",
            Look::Press => "Press",
        }))
    }
}

impl SetsValue<Transform> for Look {
    fn with_value(self, view: Transform) -> Look {
        match self {
            Look::Zoom(_) => Look::Zoom(view),
            other => other,
        }
    }
}

/// A picture as large as its room.
#[derive(Default)]
struct Viewer {
    view: Transform,
    /// The room around it, for the ring of the keyboard's focus.
    around: f64,
    refused: bool,
}

impl Viewer {
    fn zoomed(scale: f64) -> Viewer {
        Viewer { view: Transform { scale, ..Transform::default() }, ..Viewer::default() }
    }
}

/// A picture of squares, so that where it is and how large shows.
pub(in crate::controls) fn checks<C>() -> Element<C> {
    let dot = |x: u32, y: u32| {
        let light = (x / 50 + y / 50).is_multiple_of(2);
        let corner = x < 50 && y < 50;
        let color = match (corner, light) {
            (true, _) => [0xE8, 0x9B, 0x2A],
            (false, true) => [0x3D, 0x7E, 0xC9],
            (false, false) => [0x1C, 0x2F, 0x4A],
        };
        [color[0], color[1], color[2], 0xFF]
    };
    let pixels: Vec<u8> = (0..300).flat_map(|y| (0..400).flat_map(move |x| dot(x, y))).collect();
    let held = Image::new(400, 300, pixels, Alpha::Straight).expect("its pixels fill it");
    image(ImageSource::held(held), Text::verbatim("Squares")).into_element()
}

impl Component for Viewer {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        stack![zoomable(checks(), &self.view, Look::Zoom)].padding(self.around)
    }

    fn run(&mut self, command: Look, _: &mut Cx<Viewer>) {
        match command {
            Look::Zoom(view) => self.view = view,
            Look::Press => {}
        }
    }

    fn command_state(&self, command: &Look) -> CommandState {
        if self.refused && matches!(command, Look::Zoom(_)) {
            CommandState::unavailable(Text::verbatim("The picture is still loading."))
        } else {
            CommandState::available()
        }
    }
}

/// Shows `viewer` with the picture as large as its room.
fn shown(viewer: Viewer) -> TestApp {
    let mut app = TestApp::showing(viewer);
    app.resize(400, 300);
    app.settle();
    app
}

fn zoom(app: &mut TestApp) -> String {
    app.find(Role::Group, "Picture").value()
}

/// Where the squares are drawn: their left and top edges, width and height.
fn squares(app: &mut TestApp) -> [i32; 4] {
    app.find(Role::Image, "Squares").place().expect("they show")
}

#[test]
fn it_shows_the_whole_of_its_content_until_the_person_zooms() {
    let mut app = shown(Viewer::default());
    assert_eq!(zoom(&mut app), "100%");
    assert_eq!(squares(&mut app), [0, 0, 400, 300]);
    app.check_accessibility();
}

#[test]
fn ctrl_with_the_wheel_zooms_about_the_pointer() {
    let mut app = shown(Viewer::default());
    // Four notches double it, and the corner under the pointer stays.
    for _ in 0..4 {
        app.turn_wheel_at((0.0, 0.0), -1.0, Modifiers::CTRL);
    }
    assert_eq!(zoom(&mut app), "200%");
    assert_eq!(squares(&mut app), [0, 0, 800, 600]);
    app.turn_wheel_at((0.0, 0.0), 40.0, Modifiers::CTRL);
    assert_eq!(zoom(&mut app), "100%", "no smaller than it fits");
    app.turn_wheel_at((0.0, 0.0), -40.0, Modifiers::CTRL);
    assert_eq!(zoom(&mut app), "800%", "and no larger than eight times");
}

#[test]
fn a_double_press_zooms_to_the_place_and_back() {
    let mut app = shown(Viewer::default());
    let press = |app: &mut TestApp| {
        app.tap_at((399.0, 299.0));
        app.tap_at((399.0, 299.0));
        app.settle();
    };
    press(&mut app);
    assert_eq!(zoom(&mut app), "200%");
    let [x, y, width, height] = squares(&mut app);
    assert_eq!([width, height], [800, 600]);
    assert!((-400..=-398).contains(&x) && (-300..=-298).contains(&y), "it is at {x}, {y}");
    app.advance(Duration::from_secs(1));
    press(&mut app);
    assert_eq!(zoom(&mut app), "100%");
    assert_eq!(squares(&mut app), [0, 0, 400, 300]);
}

#[test]
fn a_drag_moves_what_is_larger_than_its_room_and_stops_at_its_edge() {
    let mut app = shown(Viewer::zoomed(2.0));
    assert_eq!(squares(&mut app), [-200, -150, 800, 600]);
    app.drag_by((200.0, 150.0), Vector::new(-50.0, 30.0));
    assert_eq!(squares(&mut app), [-250, -120, 800, 600]);
    app.drag_by((10.0, 10.0), Vector::new(390.0, 280.0));
    assert_eq!(squares(&mut app), [0, 0, 800, 600], "no empty room beside it");
    app.press("Ctrl+0");
    app.drag_by((200.0, 150.0), Vector::new(-50.0, 30.0));
    assert_eq!(squares(&mut app), [0, 0, 400, 300], "what fits stays");
}

#[test]
fn the_standard_commands_zoom_about_the_middle() {
    let mut app = shown(Viewer::default());
    app.find(Role::Group, "Picture").perform(Action::Focus);
    app.press("Ctrl+=");
    app.press("Ctrl+=");
    app.settle();
    assert_eq!(zoom(&mut app), "200%");
    assert_eq!(squares(&mut app), [-200, -150, 800, 600]);
    app.press("Ctrl+-");
    assert_eq!(zoom(&mut app), "141%");
    app.press("Ctrl+0");
    assert_eq!(zoom(&mut app), "100%");
    (0..6).for_each(|_| app.run_standard(Standard::ZoomIn));
    assert_eq!(zoom(&mut app), "800%");
}

#[test]
fn arrow_keys_move_it_to_its_edge() {
    let mut app = shown(Viewer::zoomed(1.5));
    app.find(Role::Group, "Picture").perform(Action::Focus);
    app.press("Right");
    assert_eq!(squares(&mut app)[0], -160);
    app.press("Right Right");
    assert_eq!(squares(&mut app)[0], -200, "its end is at the end of the room");
    app.press("Up Up Up");
    assert_eq!(squares(&mut app)[1], 0);
}

#[test]
fn the_reader_hears_the_zoom_and_changes_it() {
    let mut app = shown(Viewer::default());
    let mut picture = app.find(Role::Group, "Picture");
    picture.perform(Action::Increment);
    app.settle();
    assert_eq!(zoom(&mut app), "141%");
    app.find(Role::Group, "Picture").perform(Action::Decrement);
    assert_eq!(zoom(&mut app), "100%");
}

#[test]
fn what_cannot_run_shows_its_content_and_does_not_zoom() {
    let mut app = shown(Viewer { refused: true, ..Viewer::default() });
    app.turn_wheel_at((0.0, 0.0), -4.0, Modifiers::CTRL);
    app.tap_at((20.0, 20.0));
    app.tap_at((20.0, 20.0));
    assert_eq!(zoom(&mut app), "100%");
    app.press("Tab");
    assert!(!app.find(Role::Group, "Picture").has_focus());
}

/// A button in what is zoomed.
struct Map {
    view: Transform,
    presses: u32,
}

impl Component for Map {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        let words = text(Text::data(&format!("Pressed {}", self.presses)));
        zoomable(col![button(Look::Press), words], &self.view, Look::Zoom).into_element()
    }

    fn run(&mut self, command: Look, _: &mut Cx<Map>) {
        match command {
            Look::Zoom(view) => self.view = view,
            Look::Press => self.presses += 1,
        }
    }
}

#[test]
fn what_is_in_it_is_pressed_where_it_shows() {
    let view = Transform { offset: Vector::new(60.0, 10.0), scale: 3.0, rotation: 0.0 };
    let mut app = TestApp::showing(Map { view, presses: 0 });
    app.click(Role::Button, "Press");
    app.expect(Role::Label, "Pressed 1");
}

#[test]
fn a_view_is_held_to_its_edges_and_its_range() {
    let view = View {
        at: Transform::default(),
        frame: Size::new(400.0, 300.0),
        content: Size::new(400.0, 100.0),
        range: (1.0, 8.0),
    };
    let twice = view.sized(2.0, Point::new(400.0, 0.0));
    // As wide as the room twice over, and no higher than it.
    assert_eq!(twice.offset, Vector::new(-200.0, 0.0));
    let at = View { at: twice, ..view };
    assert!(at.is_larger() && !at.is_fitted());
    assert_eq!(at.moved(Vector::new(0.0, 50.0)), twice);
    assert_eq!(view.sized(100.0, Point::new(0.0, 0.0)).scale, 8.0);
    let close = View { range: (2.0, 4.0), ..view };
    assert_eq!(close.fitted().scale, 2.0, "as near to fitting as it goes");
}

#[test]
fn a_view_of_any_numbers_shows_and_can_be_left() {
    let far = f64::MAX;
    for (scale, offset, shows) in [
        (0.0, 0.0, "100%"),
        (-3.0, 7.0, "100%"),
        (far, far, "800%"),
        (f64::NAN, f64::NAN, "100%"),
        (f64::INFINITY, f64::NEG_INFINITY, "100%"),
    ] {
        let view = Transform { offset: Vector::new(offset, offset), scale, rotation: 0.0 };
        let mut app = shown(Viewer { view, ..Viewer::default() });
        assert_eq!(zoom(&mut app), shows, "of {scale}");
        let [x, y, width, height] = squares(&mut app);
        assert!(x <= 0 && y <= 0 && x + width >= 400 && y + height >= 300, "of {scale}");
        app.find(Role::Group, "Picture").perform(Action::Focus);
        app.press("Ctrl+= Ctrl+- Ctrl+0");
        assert_eq!(zoom(&mut app), "100%", "of {scale}");
        assert_eq!(squares(&mut app), [0, 0, 400, 300]);
    }
}

#[test]
fn no_empty_space_shows_beside_it_when_its_room_changes() {
    let offset = Vector::new(-200.0, -150.0);
    let mut app = shown(Viewer {
        view: Transform { offset, scale: 2.0, rotation: 0.0 },
        ..Viewer::default()
    });
    assert_eq!(squares(&mut app), [-400, -300, 800, 600]);
    app.resize(200, 150);
    assert_eq!(squares(&mut app), [-200, -150, 400, 300], "its corner stays in the corner");
    app.drag_by((100.0, 75.0), Vector::new(20.0, 0.0));
    assert_eq!(squares(&mut app), [-180, -150, 400, 300], "and it moves from where it shows");
    app.resize(400, 300);
    let [x, y, ..] = squares(&mut app);
    assert!(x <= 0 && y <= 0, "{x}, {y}");
}

#[test]
fn a_thousand_steps_leave_it_where_it_was() {
    let mut view = View {
        at: Transform::default(),
        frame: Size::new(400.0, 300.0),
        content: Size::new(400.0, 300.0),
        range: (1.0, 8.0),
    };
    for step in 0..1_000 {
        let point = Point::new(f64::from(step % 400), f64::from(step % 300));
        view.at = view.sized(view.at.scale * if step % 5 < 3 { 1.3 } else { 0.7 }, point);
        let held = view.held(view.at);
        assert_eq!(held, view.at);
    }
    view.at = view.sized(8.0, view.middle());
    assert_eq!(view.at.scale, 8.0);
    assert!(view.is_closest());
    view.at = view.sized(1.0, view.middle());
    assert_eq!(view.at, Transform::default());
}

#[test]
fn a_standard_command_that_would_change_nothing_says_why() {
    let view = View {
        at: Transform::default(),
        frame: Size::new(400.0, 300.0),
        content: Size::new(400.0, 300.0),
        range: (1.0, 8.0),
    };
    let reasons = |view: &View| {
        view.offered().map(|(_, state)| state.reason().map(|reason| format!("{reason:?}")))
    };
    let [closer, farther, reset] = reasons(&view);
    assert_eq!(closer, None);
    assert!(farther.is_some_and(|why| why.contains("dukui-zoom-farthest")));
    assert!(reset.is_some_and(|why| why.contains("dukui-zoom-fitted")));
    let close = View { at: view.sized(8.0, view.middle()), ..view };
    let [closer, farther, reset] = reasons(&close);
    assert!(closer.is_some_and(|why| why.contains("dukui-zoom-closest")));
    assert_eq!((farther, reset), (None, None));
}

#[test]
#[should_panic(expected = "no range above zero")]
fn a_range_that_ends_before_it_starts_is_refused() {
    let kind = zoomable(checks::<Look>(), &Transform::default(), Look::Zoom);
    let _ = kind.scale_range(4.0..=2.0).into_element();
}

#[test]
fn a_picture_zoomed_in_its_variants() {
    let view = Transform { offset: Vector::new(-40.0, 0.0), scale: 2.0, rotation: 0.0 };
    let mut app = shown(Viewer { view, around: 16.0, ..Viewer::default() });
    app.resize(232, 152);
    app.find(Role::Group, "Picture").perform(Action::Focus);
    app.press("Right");
    app.settle();
    app.snapshot_in("zoomable", Variants::one(Scheme::Dark, 100, Direction::LeftToRight));
}
