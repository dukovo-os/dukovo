// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small marks on what is pressed, drawn in the color of its words.

use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;

/// A small triangle that points down, or to the side that text runs to.
#[must_use]
pub fn arrow<C: Commands>(down: bool, token: Token) -> Element<C> {
    canvas(move |painter, cx| {
        let (width, height) = (cx.size().width, cx.size().height);
        let corners = if down {
            [(0.0, 0.0), (width, 0.0), (width / 2.0, height)]
        } else if cx.right_to_left() {
            [(width, 0.0), (0.0, height / 2.0), (width, height)]
        } else {
            [(0.0, 0.0), (width, height / 2.0), (0.0, height)]
        };
        let mut path = Path::new();
        path.move_to(Point::new(corners[0].0, corners[0].1));
        path.line_to(Point::new(corners[1].0, corners[1].1));
        path.line_to(Point::new(corners[2].0, corners[2].1));
        path.close();
        painter.fill(&path, cx.color(token));
    })
    .into_element()
    .width(Length::Fixed(8.0))
    .height(Length::Fixed(if down { 6.0 } else { 9.0 }))
}

/// The cross on what closes something.
#[must_use]
pub fn cross<C: Commands>() -> Element<C> {
    canvas(|painter, cx| {
        let (width, height) = (cx.size().width, cx.size().height);
        let mut path = Path::new();
        path.move_to(Point::new(1.0, 1.0));
        path.line_to(Point::new(width - 1.0, height - 1.0));
        path.move_to(Point::new(width - 1.0, 1.0));
        path.line_to(Point::new(1.0, height - 1.0));
        painter.stroke(&path, cx.color(Token::Text), &StrokeStyle::new(1.8));
    })
    .into_element()
    .width(Length::Fixed(9.0))
    .height(Length::Fixed(9.0))
}
