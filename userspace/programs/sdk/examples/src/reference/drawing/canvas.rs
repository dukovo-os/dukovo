// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A canvas with its own marks, by a map of the stops of a walk.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::widget::PenGesture;
use dukui::{CanvasCx, CanvasGesture, CanvasNode};

use crate::shown;

struct Walk {
    stops: Vec<Point>,
}

#[derive(Commands)]
enum WalkCommand {
    /// Adds a stop.
    Add,
    /// Removes the last stop.
    RemoveLast,
    #[command(internal)]
    Stop(Point),
}

// ANCHOR: CanvasCx
fn draw(stops: &[Point], painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>) {
    for stop in stops {
        painter.fill(&Circle::new(*stop, 6.0), cx.color(Token::Accent));
    }
    let count = stops.len().to_string();
    cx.text(painter, &count, &TextStyle::caption(), Point::new(8.0, 8.0), cx.color(Token::Text));
}
// ANCHOR_END: CanvasCx

impl Component for Walk {
    type Command = WalkCommand;

    fn view(&self) -> Element<WalkCommand> {
        let stops = self.stops.clone();
        // ANCHOR: CanvasNode
        // What the screen reader finds where the canvas draws a stop.
        let nodes = self.stops.iter().enumerate().map(|(number, stop)| {
            let around = Rect::new(Point::new(stop.x - 6.0, stop.y - 6.0), Size::new(12.0, 12.0));
            CanvasNode::new(around, Role::Image)
                .key(number)
                .name(t!("walk-marker", number = number + 1))
        });
        // ANCHOR_END: CanvasNode
        // ANCHOR: canvas
        // ANCHOR: CanvasGesture
        // ANCHOR: double_tap_at
        // ANCHOR: pen_gesture
        let taps: CanvasGesture<WalkCommand> = double_tap_at(WalkCommand::Stop);
        let squeeze = pen_gesture(|gesture| {
            (gesture == PenGesture::Squeeze).then_some(WalkCommand::RemoveLast)
        });
        let map = canvas(move |painter, cx| draw(&stops, painter, cx))
            .on_gesture(taps)
            .on_gesture(squeeze)
            .accessible(nodes)
            .redraw_when(&self.stops.len())
            .width(Length::Fixed(240.0))
            .height(Length::Fixed(140.0));
        // ANCHOR_END: pen_gesture
        // ANCHOR_END: double_tap_at
        // ANCHOR_END: CanvasGesture
        // ANCHOR_END: canvas
        col![map, row![button(WalkCommand::Add), button(WalkCommand::RemoveLast)]]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: WalkCommand, _cx: &mut Cx<Self>) {
        match command {
            WalkCommand::Add => {
                let step = self.stops.len() as f64;
                self.stops.push(Point::new(30.0 + 50.0 * step, 70.0));
            }
            WalkCommand::RemoveLast => {
                self.stops.pop();
            }
            WalkCommand::Stop(at) => self.stops.push(at),
        }
    }
}

fn walk() -> Walk {
    let stops = [(30.0, 100.0), (110.0, 50.0), (200.0, 90.0)];
    Walk { stops: stops.map(|(x, y)| Point::new(x, y)).to_vec() }
}

#[dukui::preview]
fn canvas_picture() -> App {
    shown(walk, 280.0, 220.0)
}

#[test]
fn a_stop_added_to_the_map_can_be_found() {
    let mut app = TestApp::showing(walk());
    app.click(Role::Button, "Add stop");
    app.expect(Role::Image, "Stop 4");
    app.click(Role::Button, "Remove stop");
    app.expect_none(Role::Image, "Stop 4");
}
