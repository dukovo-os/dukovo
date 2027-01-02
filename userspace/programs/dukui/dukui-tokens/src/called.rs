// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a color is called.
//!
//! It is no token, and here since windowd and the apps have to agree on it:
//! the color that a person points at with windowd's eyedropper is read to
//! them by the same name as in the app that then shows it. The names are
//! those of the theme's own colors ([`crate::spec::NamedColor`]), with brown,
//! white, black and gray. The words of a language are for whoever says them.

use crate::contrast::luminance_of;

/// The largest difference between two channels of a color that still reads
/// as a gray, and the largest saturation: a dark color has little of the
/// first, and a light gray of a warm or a cold cast little of the second.
const GRAY_SPAN: f64 = 0.06;
const GRAY_SATURATION: f64 = 0.16;

/// From which lightness on a color is called light, and up to which dark,
/// of 100 for white.
const LIGHT: f64 = 72.0;
const DARK: f64 = 36.0;

/// The nearest name of a color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "each is the name it says")]
pub enum Name {
    White,
    Black,
    Gray,
    Red,
    Orange,
    Yellow,
    Green,
    Mint,
    Teal,
    Blue,
    Indigo,
    Purple,
    Pink,
    Brown,
}

/// Whether a color is a light or a dark one of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    /// A light one.
    Light,
    /// Neither.
    Plain,
    /// A dark one.
    Dark,
}

/// What the color of these red, green and blue is called, each a channel of
/// sRGB from 0 to 1.
#[must_use]
pub fn called(channels: [f64; 3]) -> (Name, Shade) {
    let [red, green, blue] = channels;
    let most = red.max(green).max(blue);
    let span = most - red.min(green).min(blue);
    let saturation = if most > 0.0 { span / most } else { 0.0 };
    let lightness = lightness(channels);
    if span < GRAY_SPAN || saturation < GRAY_SATURATION {
        return match lightness {
            // Nobody calls these two light or dark.
            light if light > 96.0 => (Name::White, Shade::Plain),
            dark if dark < 6.0 => (Name::Black, Shade::Plain),
            _ => (Name::Gray, shade(lightness)),
        };
    }
    let sixth = if most == red {
        ((green - blue) / span).rem_euclid(6.0)
    } else if most == green {
        (blue - red) / span + 2.0
    } else {
        (red - green) / span + 4.0
    };
    (of_hue(sixth * 60.0, saturation, most), shade(lightness))
}

/// The name of a color that is no gray, by where its hue is on the wheel, in
/// degrees.
fn of_hue(hue: f64, saturation: f64, brightness: f64) -> Name {
    match hue {
        // A dark or a dull orange is what people call brown.
        hue if (12.0..42.0).contains(&hue) && (brightness < 0.7 || saturation < 0.45) => {
            Name::Brown
        }
        hue if !(12.0..345.0).contains(&hue) => Name::Red,
        hue if hue < 42.0 => Name::Orange,
        hue if hue < 68.0 => Name::Yellow,
        hue if hue < 153.0 => Name::Green,
        hue if hue < 175.0 => Name::Mint,
        hue if hue < 198.0 => Name::Teal,
        hue if hue < 228.0 => Name::Blue,
        // The full blue of a screen lies among the indigos, which have less
        // of it.
        hue if hue < 250.0 && saturation > 0.75 => Name::Blue,
        hue if hue < 260.0 => Name::Indigo,
        hue if hue < 295.0 => Name::Purple,
        _ => Name::Pink,
    }
}

fn shade(lightness: f64) -> Shade {
    if lightness >= LIGHT {
        Shade::Light
    } else if lightness <= DARK {
        Shade::Dark
    } else {
        Shade::Plain
    }
}

/// How light a color is to the eye, from 0 for black to 100 for white: the
/// CIE's lightness.
fn lightness(channels: [f64; 3]) -> f64 {
    let luminance = luminance_of(channels);
    if luminance > 0.008_856 { 116.0 * luminance.cbrt() - 16.0 } else { 903.3 * luminance }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_is_called_by_its_nearest_name_and_its_lightness() {
        for (color, name) in [
            (0x5C_8FCB, (Name::Blue, Shade::Plain)),
            (0xA9_C8EE, (Name::Blue, Shade::Light)),
            (0x00_00FF, (Name::Blue, Shade::Dark)),
            (0xFF_FFFF, (Name::White, Shade::Plain)),
            (0x00_0000, (Name::Black, Shade::Plain)),
            (0x80_8080, (Name::Gray, Shade::Plain)),
            (0xFF_FF00, (Name::Yellow, Shade::Light)),
            (0x5A_2D0C, (Name::Brown, Shade::Dark)),
            (0xFF_0000, (Name::Red, Shade::Plain)),
        ] {
            let [_, channels @ ..] = u32::to_be_bytes(color);
            assert_eq!(called(channels.map(|of| f64::from(of) / 255.0)), name, "{color:06X}");
        }
    }
}
