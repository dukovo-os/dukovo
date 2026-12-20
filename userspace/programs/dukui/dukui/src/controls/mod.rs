// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widgets of the catalog that every app starts with (section 12 of
//! the design): `text`, `image`, `button`, `toggle`, `choice`, `choices`,
//! `slider`, `progress` and `swatch`, and the text controls `text_field`,
//! `search_field`, `password_field`, `text_area`, `text_editor`,
//! `number_field` and `stepper` (sections 10.2 and 14.6), drawn from the
//! tokens of the approved canvas, and the `form!` and `section!` layouts that put a value
//! control's label before it (section 10.3).
//!
//! Each is a builder that becomes an element (`IntoElement`), whose kind
//! builds the widget the window tree keeps (`crate::widget::Widget`). A
//! control made from a command asks the window for what the command shows
//! of itself: its label for its name, whether it can run (`command_state`)
//! for its look, and the reason it cannot for its screen reader node
//! (section 17.1). `look` holds the drawing the controls share.
//!
//! When a control looks wrong, compare the token it names in `look` with
//! the theme file's `[app]` table (windowd-theme(5)); when it reads wrong,
//! compare the node of its `accessibility` with the tests of this module.

pub(crate) mod badge;
mod button;
mod choice;
mod field;
mod form;
pub(crate) mod look;
mod picture;
pub mod progress;
mod slider;
mod swatch;
mod text;
mod toggle;

#[cfg(test)]
mod golden;
#[cfg(test)]
mod tests;

pub use button::{Button, button};
pub use choice::{Choice, Several, choice, choices};
pub(crate) use field::draft_field;
pub use field::{
    Editor, Field, NumberField, number_field, password_field, search_field, stepper, text_area,
    text_editor, text_field,
};
pub use form::{form, section};
pub use picture::{Picture, image};
pub use progress::{Bar, progress};
pub use slider::{Slider, SliderValue, slider};
pub use swatch::{Swatch, swatch};
pub(crate) use text::WordsKind;
pub use text::{Mark, Words, text};
pub use toggle::{Toggle, toggle};
