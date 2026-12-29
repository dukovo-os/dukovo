// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The board's colors, read from `look.toml`, and which of them a window
//! takes: those of a dark or a light window, or the computer's own in high
//! contrast. The numbers' colors are the pictures'
//! ([`crate::pictures::DARK`]).

use dukui::style::{ByScheme, Color, ColorFile, Scheme};
use serde::Deserialize;

use crate::pictures::{DARK, LIGHT, Shade};

/// The colors of a board in a dark or a light window. `look.toml` says what
/// each is for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Palette {
    pub(crate) ground: Color,
    pub(crate) joint: Color,
    pub(crate) behind: Color,
    pub(crate) beside: Color,
    pub(crate) glaze: [Color; 2],
    pub(crate) lighter: Color,
    pub(crate) darker: Color,
    pub(crate) edge: Color,
    pub(crate) line: Color,
    pub(crate) safe: Color,
    pub(crate) safe_edge: Color,
    pub(crate) mine: Color,
    pub(crate) blown: Color,
    pub(crate) glow: Color,
}

static LOOKS: ColorFile<ByScheme<Palette>> = ColorFile::new(include_str!("../../look.toml"));

/// The colors high contrast is drawn in: the computer's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contrast {
    pub(crate) ground: Color,
    pub(crate) ink: Color,
    /// The flags, and what "Why?" points at.
    pub(crate) mark: Color,
    /// The lines between open tiles.
    pub(crate) line: Color,
}

/// How a window shows the board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Look {
    /// For a dark window.
    Dark,
    /// For a light one.
    Light,
    /// In shapes alone.
    Contrast(Contrast),
}

impl Look {
    /// That of a window in `scheme`, whose own colors are `contrast`.
    pub(crate) fn of(scheme: Scheme, contrast: impl FnOnce() -> Contrast) -> Look {
        match scheme {
            Scheme::Dark => Look::Dark,
            Scheme::Light => Look::Light,
            Scheme::HighContrast => Look::Contrast(contrast()),
        }
    }

    /// Its palette; none in high contrast.
    pub(crate) fn palette(self) -> Option<&'static Palette> {
        match self {
            Look::Dark => Some(&LOOKS.dark),
            Look::Light => Some(&LOOKS.light),
            Look::Contrast(_) => None,
        }
    }

    /// The ground and the numbers of open tiles; none in high contrast.
    pub(crate) fn shade(self) -> Option<&'static Shade> {
        match self {
            Look::Dark => Some(&DARK),
            Look::Light => Some(&LIGHT),
            Look::Contrast(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::assert_shape_shows;

    use super::*;

    #[test]
    fn a_closed_tile_stands_out_from_an_open_one() {
        for look in [Look::Dark, Look::Light] {
            let (palette, shade) =
                (look.palette().expect("a palette"), look.shade().expect("a shade"));
            let [red, green, blue] = shade.ground;
            for glaze in palette.glaze {
                // By its face, or by the edge round it.
                let edge = Color::mix(glaze, palette.edge, 0.62);
                let what = format!("a closed tile for {look:?}");
                assert_shape_shows(&what, &[glaze, edge], &[Color::rgb8(red, green, blue)]);
            }
        }
    }

    #[test]
    fn a_safe_tile_has_an_edge_that_shows() {
        for look in [Look::Dark, Look::Light] {
            let palette = look.palette().expect("a palette");
            for glaze in palette.glaze {
                // On the tile's face, or on the joint beside it.
                let what = format!("the edge of a safe tile for {look:?}");
                assert_shape_shows(&what, &[glaze, palette.joint], &[palette.safe_edge]);
            }
        }
    }
}
