// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colors of an app's own, for what no theme has a token for, such as a
//! game's garden or the lines of a map: a TOML file built into the app
//! ([`ColorFile`]), with a set for each scheme ([`ByScheme`]).

use std::ops::Deref;
use std::sync::OnceLock;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::Scheme;

/// An app's own colors, in a TOML file that is built into the app and read
/// once. `T` says what the file holds, and a color in it is text that
/// [`Color::parse`](super::Color::parse) reads:
///
/// ```
/// use dukui::prelude::*;
/// use dukui::style::{ByScheme, ColorFile};
/// use serde::Deserialize;
///
/// #[derive(Deserialize)]
/// #[serde(deny_unknown_fields)]
/// struct Garden {
///     grass: Color,
///     petals: [Color; 2],
/// }
///
/// // An app writes `include_str!("../look.toml")`.
/// static LOOK: ColorFile<ByScheme<Garden>> = ColorFile::new(
///     r##"
///     [dark]
///     grass = "#1F3B24"
///     petals = ["#FFB3C7", "#FFE08A"]
///     [light]
///     grass = "#CFE8C4"
///     petals = ["#B03060", "#8A6A00"]
///     "##,
/// );
///
/// assert_eq!(LOOK.dark.grass, Color::hex("#1F3B24"));
/// assert!(LOOK.of(Scheme::HighContrast).is_none());
/// ```
///
/// A file that does not read ends the app with the line that is wrong, so a
/// test reads each file once, and `testing::assert_words_read` holds its colors
/// to what a person can read.
#[derive(Debug)]
pub struct ColorFile<T> {
    text: &'static str,
    read: OnceLock<T>,
}

impl<T> ColorFile<T> {
    /// The colors that `text`, a TOML file, holds.
    #[must_use]
    pub const fn new(text: &'static str) -> ColorFile<T> {
        ColorFile { text, read: OnceLock::new() }
    }
}

impl<T: DeserializeOwned> Deref for ColorFile<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.read.get_or_init(|| {
            toml::from_str(self.text)
                .unwrap_or_else(|error| panic!("the app's file of colors does not read: {error}"))
        })
    }
}

/// A value for each scheme a window has: the colors of an app's own, or one
/// of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ByScheme<T> {
    /// For a dark window.
    pub dark: T,
    /// For a light one.
    pub light: T,
    /// For high contrast. An app with none draws there with the theme's
    /// tokens, which are the colors that the person chose.
    #[serde(default = "none")]
    pub high_contrast: Option<T>,
}

/// Without this serde asks a `Default` of `T`.
fn none<T>() -> Option<T> {
    None
}

impl<T> ByScheme<T> {
    /// The value for a window in `scheme`, as `cx.scheme()` gives it; none in
    /// high contrast where there is none for it.
    #[must_use]
    pub fn of(&self, scheme: Scheme) -> Option<&T> {
        match scheme {
            Scheme::Dark => Some(&self.dark),
            Scheme::Light => Some(&self.light),
            Scheme::HighContrast => self.high_contrast.as_ref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::Color;

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Look {
        ground: ByScheme<Color>,
        ring: Color,
        petals: [Color; 2],
    }

    const TEXT: &str = r##"
        ring = "#FFFFFF80"
        petals = ["#f06", "oklch(0.7 0.1 200)"]
        [ground]
        dark = "#102030"
        light = "#DDEEFF"
    "##;

    #[test]
    fn a_file_of_colors_is_read_once_by_the_shape_of_its_type() {
        static LOOK: ColorFile<Look> = ColorFile::new(TEXT);
        assert_eq!(LOOK.ring, Color::hex("#ffffff80"));
        assert_eq!(LOOK.petals[0], Color::hex("#ff0066"));
        assert!(std::ptr::eq(&raw const *LOOK, &raw const *LOOK));
    }

    #[test]
    fn each_scheme_has_its_own_and_high_contrast_may_have_none() {
        let look: Look = toml::from_str(TEXT).unwrap();
        assert_eq!(look.ground.of(Scheme::Dark), Some(&Color::hex("#102030")));
        assert_eq!(look.ground.of(Scheme::Light), Some(&Color::hex("#DDEEFF")));
        assert_eq!(look.ground.of(Scheme::HighContrast), None);
        let all: ByScheme<Color> =
            toml::from_str("dark = \"#000\"\nlight = \"#fff\"\nhigh-contrast = \"#ff0\"").unwrap();
        assert_eq!(all.of(Scheme::HighContrast), Some(&Color::hex("#ff0")));
    }

    #[test]
    fn a_color_that_is_none_names_its_line() {
        let text = TEXT.replace("#DDEEFF", "sky blue");
        let error = toml::from_str::<Look>(&text).unwrap_err().to_string();
        assert!(error.contains("line 6") && error.contains("sky blue"), "{error}");
    }

    #[test]
    #[should_panic(expected = "the app's file of colors does not read")]
    fn a_file_that_does_not_read_ends_the_test_that_asks_for_it() {
        static LOOK: ColorFile<Look> = ColorFile::new("ring = 4");
        let _ = LOOK.ring;
    }
}
