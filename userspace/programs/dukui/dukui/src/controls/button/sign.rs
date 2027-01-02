// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.sign(..)`: a button that shows one of the small signs of the system's
//! own bars, which are lines in the color of its words and no icon.

use dukui_render::color::Color;
use dukui_render::geometry::Point;

use super::super::look::{paint_cross, paint_triangle};
use crate::render::Painter;

/// How far the cross goes to each side of its middle, and how wide its lines
/// are.
const CROSS: (f64, f64) = (4.0, 1.5);

/// A sign that [`Button::sign`](super::Button::sign) shows, as the find bar
/// of a text editor has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// A triangle that points up: to the one before.
    Up,
    /// A triangle that points down: to the next one.
    Down,
    /// A cross: closes what it is on.
    Cross,
}

impl Sign {
    /// Draws the sign around `middle`.
    pub(in super::super) fn paint(self, painter: &mut Painter<'_>, middle: Point, ink: Color) {
        match self {
            Sign::Up => paint_triangle(painter, middle, true, ink),
            Sign::Down => paint_triangle(painter, middle, false, ink),
            Sign::Cross => paint_cross(painter, middle, CROSS, ink),
        }
    }
}
