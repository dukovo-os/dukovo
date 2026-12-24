// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the desktop's panels look: the grounds they are drawn on
//! ([`ground`]), what is pressed on them ([`plate`]), and the white words
//! that lie on the taskbar and on a panel's frame ([`words`]). [`toned`]
//! shows what is on the taskbar light or dark, and [`strokes`] gives a panel its own keys
//! before the search field takes them.
//!
//! The grounds are in the window color the person chose. The taskbar is
//! glass: a tint over the blurred picture that the window server draws
//! behind it, as clear as they chose, and solid when they reduce
//! transparency. A panel that opens
//! over the windows is always solid, as the menus are. In high contrast both
//! are black with a white line, as the frames of the windows are.

mod ground;
mod marks;
mod plate;
mod spot;
mod strokes;
mod toned;
mod words;

use dukui::layout::{Point, Rect};
use dukui::style::{Color, Gradient};

pub use ground::{Ground, ground};
pub use marks::{arrow, cross};
pub use plate::{AppFace, Face, Plate, mark, plate};
pub use spot::{Asked, Place, asked, spot};
pub use strokes::{Stroke, strokes};
pub use toned::{Under, toned};
pub use words::{Words, heading, link, small_heading, words};

/// White that lets all but `share` of what is under it through.
fn white(share: f32) -> Color {
    Color::rgb8(255, 255, 255).with_alpha(share)
}

/// Black that lets all but `share` of what is under it through.
fn black(share: f32) -> Color {
    Color::rgb8(0, 0, 0).with_alpha(share)
}

/// A gradient from the top of `rect` to its bottom.
fn down<const N: usize>(rect: &Rect, stops: [(f64, Color); N]) -> Gradient {
    Gradient::linear(Point::new(0.0, rect.top()), Point::new(0.0, rect.bottom()), stops)
}

/// The shine of a plate of glass: its light upper half, and its lower one.
fn shine(rect: &Rect, [top, middle, below, bottom]: [f32; 4]) -> Gradient {
    down(
        rect,
        [(0.0, white(top)), (0.5, white(middle)), (0.52, white(below)), (1.0, white(bottom))],
    )
}
