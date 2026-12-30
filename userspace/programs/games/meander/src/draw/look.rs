// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The garden's colors, read from `look.toml`, and which of them a window
//! takes: the night's, the day's, or the computer's own in high contrast.

use dukui::style::{ByScheme, Color, ColorFile, Scheme};
use serde::Deserialize;

/// The colors of the garden by night or by day. `look.toml` says what each
/// is for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Palette {
    pub(crate) ground: [Color; 2],
    pub(crate) beyond: Color,
    pub(crate) blade: Color,
    pub(crate) hedge: [Color; 4],
    pub(crate) petals: [Color; 4],
    pub(crate) heart: Color,
    pub(crate) berry: [Color; 3],
    pub(crate) golden: [Color; 3],
    pub(crate) ring: Color,
    pub(crate) stalk: Color,
    pub(crate) leaf: Skin,
    pub(crate) river: Skin,
    pub(crate) tongue: Color,
    pub(crate) water: [Color; 2],
    pub(crate) shore: Color,
    pub(crate) wood: [Color; 4],
    pub(crate) stone: [Color; 3],
    pub(crate) lamp: Color,
    pub(crate) flame: [Color; 2],
    pub(crate) points: Color,
    pub(crate) night: Color,
}

/// A snake's edge, back, light, shade and pattern.
pub(crate) type Skin = [Color; 5];

static LOOKS: ColorFile<ByScheme<Palette>> = ColorFile::new(include_str!("../../look.toml"));

/// The three colors high contrast is drawn in: the computer's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contrast {
    pub(crate) ground: Color,
    pub(crate) ink: Color,
    /// What the person steers and what is worth most.
    pub(crate) mark: Color,
}

/// How a window shows the garden.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Look {
    /// By night, for a dark window.
    Night,
    /// By day, for a light one.
    Day,
    /// In shapes alone.
    Contrast(Contrast),
}

impl Look {
    /// That of a window in `scheme`, whose own colors are `contrast`.
    pub(crate) fn of(scheme: Scheme, contrast: impl FnOnce() -> Contrast) -> Look {
        match scheme {
            Scheme::Dark => Look::Night,
            Scheme::Light => Look::Day,
            Scheme::HighContrast => Look::Contrast(contrast()),
        }
    }

    /// What tells it from another in a key.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Look::Night => "night",
            Look::Day => "day",
            Look::Contrast(_) => "contrast",
        }
    }

    /// Its palette; none in high contrast.
    pub(crate) fn palette(self) -> Option<&'static Palette> {
        match self {
            Look::Night => Some(&LOOKS.dark),
            Look::Day => Some(&LOOKS.light),
            Look::Contrast(_) => None,
        }
    }
}

impl PartialEq for Look {
    fn eq(&self, other: &Look) -> bool {
        match (self, other) {
            (Look::Night, Look::Night) | (Look::Day, Look::Day) => true,
            (Look::Contrast(own), Look::Contrast(others)) => own == others,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{assert_shape_shows, assert_words_read};

    use super::*;

    #[test]
    fn what_is_played_with_stands_out_from_the_ground() {
        for (name, palette) in [("dark", &LOOKS.dark), ("light", &LOOKS.light)] {
            // A thing with an edge of its own may stand out by the edge or
            // by its face.
            let things = [
                ("berry", &palette.berry[..2]),
                ("golden", &palette.golden[..2]),
                ("ring", &[palette.ring][..]),
                ("leaf", &palette.leaf[..3]),
                ("river", &palette.river[..3]),
            ];
            for (thing, colors) in things {
                assert_shape_shows(&format!("{thing} in {name}"), colors, &palette.ground);
            }
            assert_words_read(&format!("points in {name}"), palette.points, &palette.ground);
        }
    }

    #[test]
    fn the_two_snakes_differ_in_more_than_their_color() {
        // Their brightness says nothing: the patterns on their backs do
        // (`draw/snake.rs`), which must show on the back.
        for palette in [&LOOKS.dark, &LOOKS.light] {
            for [_, back, _, _, pattern] in [palette.leaf, palette.river] {
                assert_shape_shows("a pattern", &[pattern], &[back]);
            }
        }
    }
}
