// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's text (sections 14.4, 14.7 and 37 of the DukUI design): the
//! fonts, Parley's layout of a text for a width, the cache that keeps it,
//! trimming with an ellipsis, and the glyph runs the renderer draws.
//!
//! [`Fonts`] holds the faces the system's font index lists
//! (dukovo-font-index(5)) and those an app adds; a face's file is read the
//! first time text needs it, and a fallback font for a script only when
//! text in that script shows. A [`Shaper`] lays a text out in a
//! [`TextStyle`] with its [`Options`] and keeps the result, a [`Laid`],
//! until the text, style, options, width or scale change. Parley shapes,
//! orders and breaks the lines; DukUI trims the last line shown by whole
//! clusters, as Parley has no ellipsis (fact 4), and hands each run of
//! glyphs to `dukui-render`, which draws it from its glyph cache in gray
//! with light hinting, or in LCD where the window's look asks.
//!
//! Lengths are logical pixels throughout. Like `dukui-render`, this crate
//! depends on no other DukUI crate, and lays text out the same on every
//! host: when a text looks wrong, lay it out here with `Fonts::for_tests`
//! and compare its lines and runs with what the window shows.
#![forbid(unsafe_code)]

/// Runs a statement in measuring builds alone, so that no other build pays
/// for a count.
macro_rules! measure {
    ($counted:expr) => {
        #[cfg(feature = "measure")]
        {
            $counted;
        }
    };
}

mod cache;
mod direction;
pub mod edit;
mod fonts;
mod laid;
#[cfg(feature = "measure")]
pub mod measure;
mod setting;
mod shaper;
mod signs;
mod style;
mod trim;
#[cfg(feature = "testing")]
mod words;

pub use direction::first_strong;
pub use fonts::{Family, Fonts, IndexProblem, LeftOut, scripts};
pub use laid::{Laid, Line};
pub use shaper::{Request, Shaper};
pub use style::{
    BRAND_FAMILY, Direction, MONO_FAMILY, Numerals, Options, Parts, TextAlign, TextStyle, Truncate,
    UI_FAMILY, Weight,
};

#[cfg(test)]
mod emoji_tests;
#[cfg(test)]
mod tests;
