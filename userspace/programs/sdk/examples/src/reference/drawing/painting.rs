// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a painter draws with, by the cover of a route.

use dukui::layout::{Circle, Line, Point, Rect, RoundedRect, Size, Vector};
use dukui::prelude::*;
use dukui::render::{BlendMode, Cap, Join, Mask, Paint, Shadow, StrokeStyle};
use dukui::style::Gradient;

use crate::shown;

struct Cover;

#[derive(Commands)]
enum PosterCommand {}

fn draw(painter: &mut Painter<'_>, sky: Color, sun: Color, shade: Color) {
    let card = RoundedRect::new(Rect::new(Point::new(8.0, 8.0), Size::new(224.0, 104.0)), 8.0);
    // ANCHOR: Shadow
    let shadow = Shadow::new(Vector::new(0.0, 4.0), 12.0, shade.with_alpha(0.4));
    painter.shadow(&card, &shadow);
    // ANCHOR_END: Shadow
    // ANCHOR: Paint
    let dawn =
        Gradient::linear(Point::new(0.0, 8.0), Point::new(0.0, 112.0), [(0.0, sky), (1.0, sun)]);
    painter.fill(&card, Paint::Gradient(dawn));
    // ANCHOR_END: Paint
    // ANCHOR: BlendMode
    painter.blend(BlendMode::Screen, |painter| {
        painter.fill(&Circle::new(Point::new(180.0, 50.0), 24.0), sun);
    });
    // ANCHOR_END: BlendMode
    // ANCHOR: Mask
    let round = Mask::shape(&Circle::new(Point::new(50.0, 60.0), 30.0));
    painter.layer(1.0, Some(round), |painter| {
        painter.fill(&Rect::new(Point::new(20.0, 60.0), Size::new(60.0, 30.0)), shade);
    });
    // ANCHOR_END: Mask
    // ANCHOR: StrokeStyle
    // ANCHOR: Cap
    // ANCHOR: Join
    let trail = StrokeStyle::new(4.0).cap(Cap::Round).join(Join::Round).dashes(&[8.0, 8.0]);
    let path = Line::new(Point::new(24.0, 96.0), Point::new(216.0, 72.0));
    painter.stroke(&path, shade, &trail);
    // ANCHOR_END: Join
    // ANCHOR_END: Cap
    // ANCHOR_END: StrokeStyle
}

impl Component for Cover {
    type Command = PosterCommand;

    fn view(&self) -> Element<PosterCommand> {
        col![
            canvas(|painter, cx| {
                let (sky, sun) = (cx.color(Token::Accent), cx.color(Token::Warn));
                draw(painter, sky, sun, cx.color(Token::Text));
            })
            .width(Length::Fixed(240.0))
            .height(Length::Fixed(120.0))
        ]
        .padding(Space::Margin)
        .into_element()
    }

    fn run(&mut self, command: PosterCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn paint_picture() -> App {
    shown(|| Cover, 280.0, 160.0)
}
