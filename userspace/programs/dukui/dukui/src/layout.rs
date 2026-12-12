// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shapes, places and sizes in logical pixels (section 11). The layout
//! itself comes with PR 2e; these are the shapes a canvas's painter fills,
//! strokes and clips to (section 22.1).

pub use dukui_render::geometry::{
    Circle, Line, Path, Point, Rect, RoundedRect, Shape, Size, Transform, Vector,
};
