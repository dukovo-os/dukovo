// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `crop_frame`: what a press takes, where the ends stop, the keys,
//! the screen reader, and the frame in a picture that is zoomed.

use dukui_platform::CursorShape;

use super::{End, Held, Room, crop_frame};
use crate::access::{Action, Role};
use crate::command::SetsValue;
use crate::element::{Element, IntoElement};
use crate::layout::{Length, Point, Rect, Size, Transform, Vector};
use crate::style::Color;
use crate::testing::{TestApp, Variants};
use crate::widget::{PointerEvent, PointerPhase};
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, canvas, stack, zoomable};

#[derive(Clone, Debug, PartialEq)]
enum Shot {
    Keep(Rect),
    Zoom(Transform),
    Mark(Point),
}

impl Commands for Shot {
    fn id(&self) -> &'static str {
        match self {
            Shot::Keep(_) => "shot.keep",
            Shot::Zoom(_) => "shot.zoom",
            Shot::Mark(_) => "shot.mark",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Shot::Keep(_) => "Part to keep",
            Shot::Zoom(_) => "Zoom",
            Shot::Mark(_) => "Mark",
        }))
    }
}

impl SetsValue<Rect> for Shot {
    fn with_value(self, part: Rect) -> Shot {
        match self {
            Shot::Keep(_) => Shot::Keep(part),
            other => other,
        }
    }
}

impl SetsValue<Transform> for Shot {
    fn with_value(self, view: Transform) -> Shot {
        match self {
            Shot::Zoom(_) => Shot::Zoom(view),
            other => other,
        }
    }
}

/// A picture of 200 by 100 with the part to keep, or to draw on.
struct Capture {
    part: Rect,
    view: Transform,
    crops: bool,
    refused: bool,
    marks: Vec<Point>,
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(x, y), Size::new(width, height))
}

impl Capture {
    fn cropping(part: Rect) -> Capture {
        let view = Transform::default();
        Capture { part, view, crops: true, refused: false, marks: Vec::new() }
    }
}

impl Component for Capture {
    type Command = Shot;

    fn view(&self) -> Element<Shot> {
        let picture = canvas(|painter, cx| {
            let sky = Rect::new(Point::default(), cx.size());
            painter.fill(&sky, Color::rgb8(0x9C, 0xC4, 0xE8));
            painter.fill(&rect(120.0, 40.0, 50.0, 40.0), Color::rgb8(0xE8, 0x9B, 0x2A));
        })
        .on_pointer(|event: PointerEvent| {
            (event.phase() == PointerPhase::Down).then(|| Shot::Mark(event.position()))
        })
        .describe(match self.marks.last() {
            Some(at) => Text::data(&format!("Marked at {} and {}", at.x, at.y)),
            None => Text::verbatim("Screen"),
        });
        let frame = self.crops.then(|| crop_frame(self.part, Shot::Keep));
        let drawn = stack![picture, frame].width(Length::Fixed(200.0)).height(Length::Fixed(100.0));
        zoomable(drawn, &self.view, Shot::Zoom).into_element()
    }

    fn run(&mut self, command: Shot, _: &mut Cx<Capture>) {
        match command {
            Shot::Keep(part) => self.part = part,
            Shot::Zoom(view) => self.view = view,
            Shot::Mark(at) => self.marks.push(at),
        }
    }

    fn command_state(&self, command: &Shot) -> CommandState {
        if self.refused && matches!(command, Shot::Keep(_)) {
            CommandState::unavailable(Text::verbatim("There is no picture."))
        } else {
            CommandState::available()
        }
    }
}

fn shown(capture: Capture) -> TestApp {
    let mut app = TestApp::showing(capture);
    app.resize(200, 100);
    app.settle();
    app
}

/// The left, top, right and bottom edge, as the screen reader reads them.
fn edges(app: &mut TestApp) -> [String; 4] {
    ["Left edge", "Top edge", "Right edge", "Bottom edge"]
        .map(|edge| app.find(Role::Slider, edge).value())
}

#[test]
fn a_press_takes_a_handle_an_edge_or_the_whole() {
    let part = rect(50.0, 20.0, 100.0, 60.0);
    let at = |x, y| Held::at(Point::new(x, y), &part, 9.0);
    let ends = |across, down| Some(Held::Ends { across, down });
    assert_eq!(at(52.0, 18.0), ends(Some(End::Start), Some(End::Start)));
    assert_eq!(at(155.0, 85.0), ends(Some(End::Finish), Some(End::Finish)));
    assert_eq!(at(100.0, 82.0), ends(None, Some(End::Finish)));
    assert_eq!(at(70.0, 21.0), ends(None, Some(End::Start)), "between two handles");
    assert_eq!(at(80.0, 45.0), Some(Held::Whole));
    assert_eq!(at(20.0, 45.0), None, "beside it");
    assert_eq!(Held::Whole.cursor(), CursorShape::Move);
    assert_eq!(Held::HANDLES[6].cursor(), CursorShape::ColumnResize);
}

#[test]
fn an_end_stops_at_the_edge_and_before_the_other_end() {
    let (room, part) = (Room(Size::new(200.0, 100.0)), rect(50.0, 20.0, 100.0, 60.0));
    let corner = Held::HANDLES[3];
    let far = Vector::new(500.0, 500.0);
    assert_eq!(room.moved(part, corner, far, false), rect(50.0, 20.0, 150.0, 80.0));
    assert_eq!(room.moved(part, corner, -far, false), rect(50.0, 20.0, 16.0, 16.0));
    assert_eq!(room.moved(part, Held::Whole, far, false), rect(100.0, 40.0, 100.0, 60.0));
    let first = Held::HANDLES[0];
    assert_eq!(room.moved(part, first, -far, false), rect(0.0, 0.0, 150.0, 80.0));
    // A part that no longer fits its picture is as large as that.
    assert_eq!(room.fit(rect(-20.0, 90.0, 900.0, 40.0)), rect(0.0, 60.0, 200.0, 40.0));
}

#[test]
fn with_its_shape_kept_a_corner_moves_both_ends_alike() {
    let (room, part) = (Room(Size::new(200.0, 100.0)), rect(50.0, 20.0, 100.0, 50.0));
    let by = Vector::new(20.0, 100.0);
    assert_eq!(room.moved(part, Held::HANDLES[3], by, true), rect(50.0, 20.0, 120.0, 60.0));
    // The other corner stays.
    let back = Vector::new(50.0, 0.0);
    assert_eq!(room.moved(part, Held::HANDLES[0], back, true), rect(100.0, 45.0, 50.0, 25.0));
}

#[test]
fn a_drag_sets_the_part_and_goes_by_the_picture_while_it_is_zoomed() {
    let mut app = shown(Capture::cropping(rect(50.0, 20.0, 100.0, 60.0)));
    app.drag_by((150.0, 50.0), Vector::new(-30.0, 0.0));
    assert_eq!(edges(&mut app), ["50", "20", "120", "80"]);
    let view = Transform { scale: 2.0, ..Transform::default() };
    let mut app2 = Capture::cropping(rect(50.0, 20.0, 100.0, 60.0));
    app2.view = view;
    drop(app);
    let mut app = shown(app2);
    // The middle stays, so the right edge at 150 shows at 200; twenty on the
    // screen are ten of the picture.
    app.drag_by((100.0, 50.0), Vector::new(20.0, 10.0));
    assert_eq!(edges(&mut app), ["60", "25", "160", "85"]);
}

#[test]
fn a_press_on_a_zoomed_canvas_comes_in_its_own_points() {
    let mut capture = Capture::cropping(rect(0.0, 0.0, 50.0, 50.0));
    capture.crops = false;
    capture.view = Transform { scale: 2.0, ..Transform::default() };
    let mut app = shown(capture);
    app.tap_at((40.0, 30.0));
    app.find(Role::Image, "Marked at 70 and 40");
}

#[test]
fn the_keys_move_the_frame_and_its_lower_right_corner() {
    let mut app = shown(Capture::cropping(rect(50.0, 20.0, 100.0, 60.0)));
    app.find(Role::Group, "Part to keep").perform(Action::Focus);
    app.press("Right Down Down");
    assert_eq!(edges(&mut app), ["51", "22", "151", "82"]);
    app.press("Shift+Left Shift+Up");
    assert_eq!(edges(&mut app), ["51", "22", "150", "81"]);
    app.press("Ctrl+Left Ctrl+Shift+Right");
    assert_eq!(edges(&mut app), ["41", "22", "150", "81"]);
    app.check_accessibility();
}

#[test]
fn the_reader_moves_each_edge() {
    let mut app = shown(Capture::cropping(rect(50.0, 20.0, 100.0, 60.0)));
    app.find(Role::Slider, "Left edge").perform(Action::Increment);
    app.find(Role::Slider, "Bottom edge").perform(Action::Decrement);
    app.find(Role::Slider, "Top edge").perform(Action::SetValue(5.0));
    assert_eq!(edges(&mut app), ["51", "5", "150", "79"]);
}

#[test]
fn a_frame_that_cannot_run_moves_by_nothing() {
    let mut capture = Capture::cropping(rect(50.0, 20.0, 100.0, 60.0));
    capture.refused = true;
    let mut app = shown(capture);
    app.drag_by((100.0, 50.0), Vector::new(20.0, 10.0));
    assert_eq!(edges(&mut app), ["50", "20", "150", "80"]);
}

#[test]
fn a_crop_frame_in_its_variants() {
    let mut app = shown(Capture::cropping(rect(50.0, 20.0, 100.0, 60.0)));
    app.find(Role::Group, "Part to keep").perform(Action::Focus);
    app.press("Right");
    app.settle();
    app.snapshot_in("crop-frame", Variants::ALL);
}
