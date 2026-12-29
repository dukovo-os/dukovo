// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A canvas drawn on with a mouse, a finger or a pen, by a sketch in a note.

use dukui::CursorShape;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::widget::{
    KeyCode, KeyEvent, KeyPhase, KeySet, PadControl, PadEvent, PenGesture, PointerButton,
    PointerButtons, PointerId, PointerKind, PointerSample, Tilt, Tool,
};

use crate::shown;

struct Sketch {
    dots: Vec<(f64, f64, f64)>,
    erasing: bool,
}

impl Default for Sketch {
    fn default() -> Sketch {
        let dots = (0..24).map(|i| {
            let along = f64::from(i);
            (20.0 + along * 8.0, 60.0 + (along / 3.0).sin() * 24.0, 2.0 + along / 8.0)
        });
        Sketch { dots: dots.collect(), erasing: false }
    }
}

#[derive(Commands)]
enum SketchCommand {
    /// Draws a dot.
    #[command(internal)]
    Dot { x: f64, y: f64, radius: f64 },
    /// Takes the last dot away.
    RemoveLast,
    /// Changes between the pen and the eraser.
    SwitchTool,
}

// ANCHOR: PointerEvent
// ANCHOR: PointerPhase
fn draw(event: PointerEvent) -> Option<SketchCommand> {
    let drawing = matches!(event.phase(), PointerPhase::Down | PointerPhase::Move);
    if !drawing || !pressed(event.buttons()) {
        return None;
    }
    let at = event.position();
    let radius = width(event.kind(), event.pressure());
    Some(SketchCommand::Dot { x: at.x, y: at.y, radius })
}
// ANCHOR_END: PointerPhase
// ANCHOR_END: PointerEvent

// ANCHOR: PointerKind
fn width(kind: PointerKind, pressure: Option<f32>) -> f64 {
    match kind {
        PointerKind::Pen => 1.0 + 5.0 * f64::from(pressure.unwrap_or(0.5)),
        PointerKind::Touch => 6.0,
        _ => 3.0,
    }
}
// ANCHOR_END: PointerKind

// ANCHOR: PointerButtons
// ANCHOR: PointerButton
/// Whether the pen, the finger or the mouse's main button is down.
fn pressed(buttons: &PointerButtons) -> bool {
    buttons.contains(PointerButton::Primary)
}
// ANCHOR_END: PointerButton
// ANCHOR_END: PointerButtons

// ANCHOR: PointerSample
// ANCHOR: Tilt
/// Every report since the last event, so a fast stroke keeps its shape.
#[allow(dead_code, reason = "a brush that leans calls it")]
fn leans(samples: &[PointerSample]) -> impl Iterator<Item = (Point, Option<Tilt>)> {
    samples.iter().map(|sample| (sample.position(), sample.tilt()))
}
// ANCHOR_END: Tilt
// ANCHOR_END: PointerSample

// ANCHOR: Tool
// ANCHOR: PointerId
/// The finger or pen an event is about, and whether it is the eraser end.
#[allow(dead_code, reason = "a drawing app with several fingers calls it")]
fn eraser(event: &PointerEvent) -> (PointerId, bool) {
    (event.pointer(), event.tool() == Some(Tool::Eraser))
}
// ANCHOR_END: PointerId
// ANCHOR_END: Tool

// ANCHOR: KeyEvent
// ANCHOR: KeyPhase
// ANCHOR: KeyCode
fn key(event: KeyEvent) -> Option<SketchCommand> {
    (event.phase() == KeyPhase::Down && event.code() == KeyCode::Backspace)
        .then_some(SketchCommand::RemoveLast)
}
// ANCHOR_END: KeyCode
// ANCHOR_END: KeyPhase
// ANCHOR_END: KeyEvent

// ANCHOR: KeySet
/// Whether the person holds Space, which drags the page instead of drawing.
#[allow(dead_code, reason = "a canvas that pans calls it")]
fn panning(held: &KeySet) -> bool {
    held.contains(KeyCode::Space)
}
// ANCHOR_END: KeySet

// ANCHOR: PadEvent
// ANCHOR: PadControl
fn pad(event: PadEvent) -> Option<SketchCommand> {
    match event.control() {
        PadControl::Button { .. } => Some(SketchCommand::RemoveLast),
        _ => None,
    }
}
// ANCHOR_END: PadControl
// ANCHOR_END: PadEvent

impl Component for Sketch {
    type Command = SketchCommand;

    fn view(&self) -> Element<SketchCommand> {
        let dots = self.dots.clone();
        canvas(move |painter, cx| {
            for &(x, y, radius) in &dots {
                painter.fill(&Circle::new(Point::new(x, y), radius), cx.color(Token::Text));
            }
        })
        .on_pointer(draw)
        .on_key(key)
        .on_pad(pad)
        // ANCHOR: PenGesture
        .on_gesture(pen_gesture(|gesture| match gesture {
            PenGesture::DoubleTap => Some(SketchCommand::SwitchTool),
            PenGesture::Squeeze => Some(SketchCommand::RemoveLast),
            _ => None,
        }))
        // ANCHOR_END: PenGesture
        // ANCHOR: CursorShape
        .cursor(if self.erasing { CursorShape::Default } else { CursorShape::Crosshair })
        // ANCHOR_END: CursorShape
        .describe(t!("sketch-picture"))
        .into_element()
    }

    fn run(&mut self, command: SketchCommand, _cx: &mut Cx<Self>) {
        match command {
            SketchCommand::Dot { x, y, .. } if self.erasing => {
                self.dots.retain(|dot| (dot.0 - x).hypot(dot.1 - y) > 8.0);
            }
            SketchCommand::Dot { x, y, radius } => self.dots.push((x, y, radius)),
            SketchCommand::RemoveLast => {
                self.dots.pop();
            }
            SketchCommand::SwitchTool => self.erasing = !self.erasing,
        }
    }
}

#[dukui::preview]
fn pointer_event_picture() -> App {
    shown(Sketch::default, 240.0, 120.0)
}

#[test]
fn the_sketch_is_described() {
    let mut app = TestApp::showing(Sketch::default());
    app.expect(Role::Image, "A wavy line");
}
