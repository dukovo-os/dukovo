// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Marks drawn over a picture and the part of it to keep, by a plan of a
//! garden.

use dukui::access::Role;
use dukui::image::Alpha;
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::testing::TestApp;
use dukui::widget::{PointerButton, PointerEvent, PointerPhase};

use crate::shown;

struct Markup {
    plan: Image,
    marks: Vec<Path>,
    keep: Option<Rect>,
    view: Transform,
}

#[derive(Commands)]
enum MarkupCommand {
    /// Shows the frame that says which part to keep, or takes it away.
    Crop(bool),
    /// Sets the part to keep.
    Keep(Rect),
    /// Zooms the plan.
    #[command(view)]
    Zoom(Transform),
    #[command(internal)]
    Begin(Point),
    #[command(internal)]
    Draw(Point),
    #[command(internal)]
    Erase(Point),
}

const PLAN: Size = Size::new(320.0, 200.0);

/// A press draws a mark, and the right button takes away the mark under it.
fn drawn(event: PointerEvent) -> Option<MarkupCommand> {
    match event.phase() {
        PointerPhase::Down if event.button() == Some(PointerButton::Secondary) => {
            Some(MarkupCommand::Erase(event.position()))
        }
        PointerPhase::Down => Some(MarkupCommand::Begin(event.position())),
        PointerPhase::Move if event.buttons().contains(PointerButton::Primary) => {
            Some(MarkupCommand::Draw(event.position()))
        }
        _ => None,
    }
}

impl Component for Markup {
    type Command = MarkupCommand;

    fn view(&self) -> Element<MarkupCommand> {
        let plan = image(ImageSource::held(self.plan.clone()), t!("markup-plan"));
        let marks = self.marks.clone();
        let paper = canvas(move |painter, cx| {
            for mark in &marks {
                painter.stroke(mark, cx.color(Token::Bad), &StrokeStyle::new(4.0));
            }
        })
        .on_pointer(drawn)
        .describe(t!("markup-marks", count = self.marks.len()));
        // ANCHOR: crop_frame
        // ANCHOR: CropFrame
        let frame = self.keep.map(|part| crop_frame(part, MarkupCommand::Keep));
        let sheet = stack![plan, paper, frame]
            .width(Length::Fixed(PLAN.width))
            .height(Length::Fixed(PLAN.height));
        let sheet = zoomable(sheet, &self.view, MarkupCommand::Zoom);
        // ANCHOR_END: CropFrame
        // ANCHOR_END: crop_frame
        col![sheet, toggle(self.keep.is_some(), MarkupCommand::Crop)].padding(Space::Margin)
    }

    fn run(&mut self, command: MarkupCommand, _cx: &mut Cx<Self>) {
        match command {
            MarkupCommand::Crop(on) => {
                self.keep = on.then(|| Rect::new(Point::default(), PLAN).inset(24.0));
            }
            MarkupCommand::Keep(part) => self.keep = Some(part),
            MarkupCommand::Zoom(view) => self.view = view,
            MarkupCommand::Begin(at) => {
                let mut mark = Path::new();
                mark.move_to(at);
                self.marks.push(mark);
            }
            MarkupCommand::Draw(to) => {
                if let Some(mark) = self.marks.last_mut() {
                    mark.line_to(to);
                }
            }
            // ANCHOR: is_near
            MarkupCommand::Erase(at) => self.marks.retain(|mark| !mark.is_near(at, 8.0)),
            // ANCHOR_END: is_near
        }
    }

    fn command_state(&self, command: &MarkupCommand) -> CommandState {
        match command {
            MarkupCommand::Keep(_) if self.keep.is_none() => {
                CommandState::unavailable(t!("markup-no-frame"))
            }
            _ => CommandState::available(),
        }
    }
}

/// Beds of a garden between paths.
fn garden() -> Image {
    let (path, bed, pond) = ([0xE4, 0xDC, 0xC6], [0x8F, 0xB5, 0x74], [0x7F, 0xB2, 0xCC]);
    let pixels = (0..200_u32).flat_map(|row| {
        (0..320_u32).flat_map(move |column| {
            let between = row % 64 < 10 || column % 100 < 10;
            let [red, green, blue] = match (between, column / 100, row / 64) {
                (true, ..) => path,
                (false, 1, 1) => pond,
                _ => bed,
            };
            [red, green, blue, 0xFF]
        })
    });
    Image::new(320, 200, pixels.collect(), Alpha::Straight).expect("a color for each pixel")
}

fn markup() -> Markup {
    Markup { plan: garden(), marks: Vec::new(), keep: None, view: Transform::default() }
}

fn marked() -> Markup {
    let mut mark = Path::new();
    mark.move_to(Point::new(60.0, 40.0));
    mark.quad_to(Point::new(150.0, 30.0), Point::new(200.0, 110.0));
    let part = Rect::new(Point::new(40.0, 24.0), Size::new(210.0, 130.0));
    Markup { marks: vec![mark], keep: Some(part), ..markup() }
}

#[dukui::preview]
fn crop_frame_picture() -> App {
    shown(marked, 368.0, 300.0)
}

#[test]
fn a_mark_is_drawn_and_taken_away_and_a_part_kept() {
    let mut app = TestApp::showing(markup());
    app.expect(Role::Image, "No marks");
    let [left, top, ..] = app.find(Role::Image, "Plan of the garden").place().expect("it shows");
    let at = |x: i32, y: i32| (f64::from(left + x), f64::from(top + y));
    app.drag_by(at(60, 40), Vector::new(60.0, 30.0));
    app.expect(Role::Image, "One mark");
    app.right_click_at(at(120, 70));
    app.expect(Role::Image, "No marks");
    app.click(Role::CheckBox, "Choose the part to keep");
    app.press("Shift+Tab Ctrl+Shift+Left Down");
    assert_eq!(app.find(Role::Slider, "Right edge").value(), "286");
    assert_eq!(app.find(Role::Slider, "Top edge").value(), "25");
}
