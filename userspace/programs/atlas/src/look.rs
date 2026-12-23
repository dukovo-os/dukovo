// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the parts of the window look that only Atlas has: what is pressed on
//! its frame and in its address ([`press`]), and the grounds its parts lie
//! on ([`ground`]). Everything else is drawn by DukUI.

mod ground;
mod press;

use dukui::layout::{Point, Rect};
use dukui::style::{Color, Gradient};

pub use ground::{Ground, ground};
pub use press::{Face, Press, press};

/// White that lets all but `share` of what is under it through.
fn white(share: f32) -> Color {
    Color::rgb8(255, 255, 255).with_alpha(share)
}

/// Black that lets all but `share` of what is under it through.
fn black(share: f32) -> Color {
    Color::rgb8(0, 0, 0).with_alpha(share)
}

/// A gradient from the top of `rect` to its bottom.
fn down(rect: &Rect, top: Color, bottom: Color) -> Gradient {
    let stops = [(0.0, top), (1.0, bottom)];
    Gradient::linear(Point::new(0.0, rect.top()), Point::new(0.0, rect.bottom()), stops)
}
