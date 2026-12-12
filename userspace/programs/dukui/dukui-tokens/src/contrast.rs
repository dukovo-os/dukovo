// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! WCAG 2.2's contrast ratio of two colors.

use crate::value::Color;

/// The relative luminance of `color`, 0 for black to 1 for white, as
/// WCAG 2.2 defines it (success criterion 1.4.3): the sRGB channels are
/// made linear, and weighted by how much each adds to the eye's
/// sense of brightness. How much the color covers is not part of it.
pub fn luminance(color: Color) -> f64 {
    let linear = |channel: u8| {
        let share = f64::from(channel) / 255.0;
        if share <= 0.04045 { share / 12.92 } else { ((share + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(color.red) + 0.7152 * linear(color.green) + 0.0722 * linear(color.blue)
}

/// The contrast ratio of `one` and `other`, from 1 for two colors that
/// are alike to 21 for black and white, whichever is the lighter.
pub fn ratio(one: Color, other: Color) -> f64 {
    let (one, other) = (luminance(one), luminance(other));
    let (lighter, darker) = if one > other { (one, other) } else { (other, one) };
    (lighter + 0.05) / (darker + 0.05)
}
