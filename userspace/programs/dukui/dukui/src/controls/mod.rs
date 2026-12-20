// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The six widgets of the catalog that every app starts with (section 12 of
//! the design): `text`, `image`, `button`, `toggle`, `progress` and
//! `swatch`, drawn from the tokens of the approved canvas.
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
pub(crate) mod look;
mod picture;
pub mod progress;
mod swatch;
mod text;
mod toggle;

#[cfg(test)]
mod golden;
#[cfg(test)]
mod tests;

pub use button::{Button, button};
pub use picture::{Picture, image};
pub use progress::{Bar, progress};
pub use swatch::{Swatch, swatch};
pub(crate) use text::WordsKind;
pub use text::{Mark, Words, text};
pub use toggle::{Toggle, toggle};
