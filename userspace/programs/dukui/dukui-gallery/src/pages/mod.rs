// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One component for each page of the gallery.

pub mod bars;
pub mod buttons;
pub mod charts;
pub mod choices;

pub mod containers;
pub mod display;
pub mod drawing;
pub mod fields;
pub mod files;
pub mod games;
pub mod lists;
pub mod numbers;
#[path = "../../../dukui/tests/custom_widget/rating.rs"]
mod rating;
pub mod reading;
mod scenery;
pub mod sliders;
pub mod source;
pub mod text;
pub mod welcome;
pub mod work;

use dukui::image::{Alpha, Image};
use dukui::prelude::*;

/// A small picture made here, so that the gallery ships no file.
pub fn gradient() -> Image {
    let pixels = (0..=255u8).flat_map(|red| [red, 0x66, 0x99, 0xff]).cycle().take(256 * 144 * 4);
    Image::new(256, 144, pixels.collect(), Alpha::Straight).expect("4 bytes for each pixel")
}

/// A widget, or a few, with a short caption under it.
pub fn shown<C: 'static>(caption: Text, widget: impl IntoElement<C>) -> Element<C> {
    col![widget.into_element(), text(caption).caption()]
}

/// A control beside the same one unavailable, under their caption.
pub fn beside<C: 'static>(
    caption: Text,
    live: impl IntoElement<C>,
    locked: impl IntoElement<C>,
) -> Element<C> {
    let locked = col![locked.into_element()].accessible_name(caption.clone());
    shown(caption, wrap![live.into_element(), locked])
}

/// A named group, so that the screen reader tells an unavailable control
/// from its live twin.
pub fn unavailable<C: 'static>(widget: impl IntoElement<C>) -> Element<C> {
    col![widget.into_element()].accessible_name(t!("group-unavailable"))
}
