// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small signs that stand beside words: the cross of a
//! tab, the plus for one more, and the arrows of the address and of what
//! opens a menu.

use dukui::layout::{Path, Point};
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;
use dukui::widget::Direction;

use super::sized;

/// What a sign says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// Close it.
    Cross,
    /// One more.
    Plus,
    /// What is beneath comes next, toward the end of the line.
    Beneath,
    /// A menu opens under it.
    Below,
    /// Let a drive go, so that it can be taken out.
    Eject,
}

/// `sign`, `points` wide and high, in the color `color`.
#[must_use]
pub fn sign<V: Commands>(sign: Sign, points: f64, color: Token) -> Element<V> {
    let drawn = canvas::<V>(move |painter, cx| {
        let side = cx.size().width;
        // Each sign keeps clear of the edges by what its line is wide.
        let at = |x: f64, y: f64| {
            let x = if cx.direction() == Direction::RightToLeft { 1.0 - x } else { x };
            Point::new(1.0 + x * (side - 2.0), 1.0 + y * (side - 2.0))
        };
        let mut path = Path::new();
        let mut line = |points: &[Point]| {
            path.move_to(points[0]);
            points[1..].iter().for_each(|&point| path.line_to(point));
        };
        match sign {
            Sign::Cross => {
                line(&[at(0.0, 0.0), at(1.0, 1.0)]);
                line(&[at(1.0, 0.0), at(0.0, 1.0)]);
            }
            Sign::Plus => {
                line(&[at(0.5, 0.0), at(0.5, 1.0)]);
                line(&[at(0.0, 0.5), at(1.0, 0.5)]);
            }
            Sign::Beneath => line(&[at(0.2, 0.0), at(0.9, 0.5), at(0.2, 1.0)]),
            Sign::Below => line(&[at(0.0, 0.2), at(1.0, 0.2), at(0.5, 0.9)]),
            Sign::Eject => {
                line(&[at(0.5, 0.05), at(1.0, 0.6), at(0.0, 0.6)]);
                line(&[at(0.0, 0.75), at(1.0, 0.75), at(1.0, 0.95), at(0.0, 0.95)]);
            }
        }
        let color = cx.color(color);
        match sign {
            Sign::Cross | Sign::Plus => painter.stroke(&path, color, &StrokeStyle::new(1.4)),
            Sign::Beneath | Sign::Below | Sign::Eject => painter.fill(&path, color),
        }
    });
    sized(drawn, points)
}
