// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the parts of the window look that only Atlas has: what is pressed on
//! its frame and in its address ([`press`]), the grounds its parts lie on
//! ([`ground`]) and the icons of apps. Everything else is drawn by DukUI.

mod column;
mod ends;
mod framed;
mod ground;
mod inset;
mod like;
mod pairs;
mod past;
mod press;
mod room;
mod sign;
mod steps;
mod stops;
mod toned;

use dukui::FileRef;
use dukui::layout::{Length, Point, Rect};
use dukui::prelude::{Commands, Element, ImageSource, IntoElement};
use dukui::style::{Color, Gradient};

pub use column::{Column, column};
pub use ends::ends;
pub use framed::{framed, print};
pub use ground::{Ground, ground};
pub use inset::Inset;
pub use like::high_as;
pub use pairs::pairs;
pub use past::tag;
pub use press::{Face, Press, press};
pub use room::{room, used};
pub use sign::{Sign, sign};
pub use steps::{Folded, steps};
pub use stops::{Stop, Stops, stops};
pub use toned::toned;

/// The line at the foot of a window with what is said there and its buttons.
#[must_use]
pub fn foot<V: Commands>(content: impl IntoElement<V>) -> Element<V> {
    ground(Ground::Area, Inset::of(9.0, 14.0).around(content)).width(Length::Fill)
}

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

/// `element`, `points` wide and high.
#[must_use]
pub fn sized<V: Commands>(element: impl IntoElement<V>, points: f64) -> Element<V> {
    element.width(Length::Fixed(points)).height(Length::Fixed(points))
}

/// The icon of an app, `points` large: the picture in `icon`, or a plain
/// program's for one that has none.
#[must_use]
pub fn app_icon<V: Commands>(icon: Option<&FileRef>, points: f64) -> Element<V> {
    match icon {
        Some(file) => sized(dukui::image::decorative(ImageSource::file(file)), points),
        None => sized(dukui::icon::decorative("application-x-executable"), points),
    }
}
