// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shapes on a canvas, by the route of a trip.

use dukui::access::Role;
use dukui::canvas;
use dukui::prelude::*;
use dukui::render::{StrokeStyle, Transform};
use dukui::style::Token;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Route;

#[derive(Commands)]
enum RouteCommand {}

impl Component for Route {
    type Command = RouteCommand;

    fn view(&self) -> Element<RouteCommand> {
        canvas(|painter, cx| {
            let ink = cx.color(Token::Text);
            let accent = cx.color(Token::Accent);
            let pen = StrokeStyle::new(2.0);
            // ANCHOR: RoundedRect
            let map =
                RoundedRect::new(Rect::new(Point::new(8.0, 8.0), Size::new(204.0, 84.0)), 8.0);
            painter.stroke(&map, ink, &pen);
            // ANCHOR_END: RoundedRect
            // ANCHOR: Line
            painter.stroke(
                &Line::new(Point::new(24.0, 74.0), Point::new(96.0, 40.0)),
                accent,
                &pen,
            );
            // ANCHOR_END: Line
            // ANCHOR: Circle
            painter.fill(&Circle::new(Point::new(24.0, 74.0), 6.0), accent);
            // ANCHOR_END: Circle
            // ANCHOR: Path
            // ANCHOR: Shape
            // A `Path` is a `Shape`, as a rectangle, a circle and a line are.
            let mut road = Path::new();
            road.move_to(Point::new(96.0, 40.0));
            road.quad_to(Point::new(140.0, 10.0), Point::new(188.0, 60.0));
            painter.stroke(&road, accent, &pen);
            // ANCHOR_END: Shape
            // ANCHOR_END: Path
            // ANCHOR: render-Transform
            let shift = Transform::translate(Vector::new(188.0, 60.0));
            painter.transform(shift, |painter| {
                painter.fill(&Circle::new(Point::new(0.0, 0.0), 6.0), accent);
            });
            // ANCHOR_END: render-Transform
        })
        .describe(t!("route-picture"))
        .into_element()
    }

    fn run(&mut self, command: RouteCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn rounded_rect_picture() -> App {
    shown(Route::default, 240.0, 120.0)
}

#[dukui::preview]
fn line_picture() -> App {
    rounded_rect_picture()
}

#[dukui::preview]
fn circle_picture() -> App {
    rounded_rect_picture()
}

#[dukui::preview]
fn path_picture() -> App {
    rounded_rect_picture()
}

#[dukui::preview]
fn shape_picture() -> App {
    rounded_rect_picture()
}

#[dukui::preview]
fn render_transform_picture() -> App {
    rounded_rect_picture()
}

#[test]
fn the_route_is_described() {
    let mut app = TestApp::showing(Route);
    app.expect(Role::Image, "The route from Lisbon to Porto");
}
