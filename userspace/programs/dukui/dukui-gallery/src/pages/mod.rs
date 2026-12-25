// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One component for each page of the gallery.

pub mod bars;
pub mod buttons;
pub mod choices;
pub mod containers;
pub mod display;
pub mod drawing;
pub mod fields;
pub mod files;
pub mod lists;
#[path = "../../../dukui/tests/custom_widget/rating.rs"]
mod rating;
pub mod sliders;
pub mod text;
pub mod welcome;

use dukui::prelude::*;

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
