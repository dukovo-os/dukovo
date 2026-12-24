// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small marks on what is pressed, drawn in the color of its words.

use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;

/// Where a triangle points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Up.
    Up,
    /// Down.
    Down,
    /// To the side that text runs to.
    On,
}

/// A small triangle that points `way`.
#[must_use]
pub fn arrow<C: Commands>(way: Way, token: Token) -> Element<C> {
    canvas(move |painter, cx| {
        let (width, height) = (cx.size().width, cx.size().height);
        let corners = match way {
            Way::Down => [(0.0, 0.0), (width, 0.0), (width / 2.0, height)],
            Way::Up => [(0.0, height), (width, height), (width / 2.0, 0.0)],
            Way::On if cx.right_to_left() => [(width, 0.0), (0.0, height / 2.0), (width, height)],
            Way::On => [(0.0, 0.0), (width, height / 2.0), (0.0, height)],
        };
        let mut path = Path::new();
        path.move_to(Point::new(corners[0].0, corners[0].1));
        path.line_to(Point::new(corners[1].0, corners[1].1));
        path.line_to(Point::new(corners[2].0, corners[2].1));
        path.close();
        painter.fill(&path, cx.ink(token));
    })
    .into_element()
    .width(Length::Fixed(8.0))
    .height(Length::Fixed(if way == Way::On { 9.0 } else { 6.0 }))
}

/// The dot before the one of a few lines that holds, which has the room
/// of one also where it does not show.
#[must_use]
pub fn dot<C: Commands>(shows: bool) -> Element<C> {
    canvas(move |painter, cx| {
        if shows {
            let bounds = Rect::new(Point::new(0.0, 0.0), cx.size());
            painter.fill(&RoundedRect::new(bounds, cx.size().width / 2.0), cx.ink(Token::Text));
        }
    })
    .into_element()
    .width(Length::Fixed(5.0))
    .height(Length::Fixed(5.0))
}

/// The cross on what closes something.
#[must_use]
pub fn cross<C: Commands>() -> Element<C> {
    crossed(9.0, 1.8, Token::Text)
}

/// The cross on a notification, which stands back behind its words.
#[must_use]
pub fn small_cross<C: Commands>() -> Element<C> {
    crossed(8.0, 1.2, Token::Muted)
}

fn crossed<C: Commands>(side: f64, thick: f64, token: Token) -> Element<C> {
    canvas(move |painter, cx| {
        let (width, height) = (cx.size().width, cx.size().height);
        let mut path = Path::new();
        path.move_to(Point::new(1.0, 1.0));
        path.line_to(Point::new(width - 1.0, height - 1.0));
        path.move_to(Point::new(width - 1.0, 1.0));
        path.line_to(Point::new(1.0, height - 1.0));
        painter.stroke(&path, cx.ink(token), &StrokeStyle::new(thick));
    })
    .into_element()
    .width(Length::Fixed(side))
    .height(Length::Fixed(side))
}
