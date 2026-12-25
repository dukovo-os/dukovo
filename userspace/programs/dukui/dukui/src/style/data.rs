// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A color from the person's data (section 15.3): one of the theme's twelve
//! named colors, which each scheme draws in a look of its own, or any other
//! color the person picked.
//!
//! A swatch, a marker and a tint take either; the named ones are read from
//! the tokens of the region they are drawn in, so a calendar's yellow is
//! the theme's yellow for that scheme.

use dukui_render::color::Color;
use dukui_tokens::{NamedColor, Resolved, Token};

use crate::window_tree::paint;

/// Holds a color from the person's data, as `swatch`, `.marker` and `.tint` take it: a
/// [`NamedColor`] or any [`Color`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DataColor {
    /// One of the theme's twelve named colors, `Token::Label(named)`.
    Named(NamedColor),
    /// Any other color, drawn as it is apart from the lightness 3:1
    /// contrast needs.
    Any(Color),
}

impl From<NamedColor> for DataColor {
    fn from(named: NamedColor) -> DataColor {
        DataColor::Named(named)
    }
}

impl From<Color> for DataColor {
    fn from(color: Color) -> DataColor {
        DataColor::Any(color)
    }
}

impl DataColor {
    /// The color itself in the scheme `tokens` resolve.
    pub(crate) fn in_scheme(self, tokens: &Resolved) -> Color {
        match self {
            DataColor::Named(named) => paint::color(tokens.color(Token::Label(named))),
            DataColor::Any(color) => color,
        }
    }
}
