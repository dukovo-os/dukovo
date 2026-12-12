// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Points, sizes, rectangles and paths in logical pixels, the painter's
//! shapes (section 22.1 of the DukUI design), and their snapping to a
//! window's device pixels at its scale (section 35.5).

/// A point in logical pixels, from the top left of what it is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// From the left.
    pub x: f64,
    /// From the top.
    pub y: f64,
}

/// A distance in logical pixels: how far, and which way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    /// To the right.
    pub x: f64,
    /// Down.
    pub y: f64,
}

/// A size in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// How wide.
    pub width: f64,
    /// How tall.
    pub height: f64,
}

/// A rectangle in logical pixels, its sides along the axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// The top left corner.
    pub origin: Point,
    /// How wide and how tall.
    pub size: Size,
}
