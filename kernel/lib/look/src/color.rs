// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot screens' colors (ADR 0964), from the locked design's boot
//! screens, and how one is laid over another.

/// A color as red, green and blue, each 0 to 255, in sRGB.
pub type Rgb = [u8; 3];

/// The ground of every screen, deep navy.
pub const NAVY: Rgb = [0x05, 0x0b, 0x16];
/// The glow at the center of the screens about a start.
pub const GLOW: Rgb = [0x0e, 0x25, 0x47];
/// Text, and "Dukovo" beside the mark.
pub const TEXT: Rgb = [0xdc, 0xe8, 0xf7];
/// Quiet text: what a screen says under its title, a crumb's trail.
pub const QUIET: Rgb = [0x8f, 0xa6, 0xc4];
/// The hints of the keys at the bottom of a screen.
pub const HINT: Rgb = [0x7f, 0x95, 0xb2];
/// The mark, and the chosen entry's words.
pub const WHITE: Rgb = [0xff, 0xff, 0xff];

/// The chosen entry's fill, laid over the ground at [`CHOSEN_FILL_ALPHA`].
pub const CHOSEN_FILL: Rgb = [70, 140, 230];
/// How much of [`CHOSEN_FILL`] covers the ground: 0.35.
pub const CHOSEN_FILL_ALPHA: u8 = 89;
/// The chosen entry's border, laid over the ground at
/// [`CHOSEN_BORDER_ALPHA`].
pub const CHOSEN_BORDER: Rgb = [160, 205, 255];
/// How much of [`CHOSEN_BORDER`] covers the ground: 0.6.
pub const CHOSEN_BORDER_ALPHA: u8 = 153;
/// The border of a key's cap and of a note, at [`CAP_BORDER_ALPHA`].
pub const CAP_BORDER_ALPHA: u8 = 89;
/// The border of the edit screen's unchangeable flags, at
/// [`FIXED_BORDER_ALPHA`], dashed.
pub const FIXED_BORDER_ALPHA: u8 = 77;
/// The edit line's and a note's fill: white at [`FIELD_FILL_ALPHA`].
pub const FIELD_FILL_ALPHA: u8 = 15;

/// The ring's track, white at [`RING_TRACK_ALPHA`].
pub const RING_TRACK_ALPHA: u8 = 38;
/// The ring's filled arc runs from this color at its top left ...
pub const RING_FROM: Rgb = [0x9e, 0xd0, 0xff];
/// ... to this one at its bottom right.
pub const RING_TO: Rgb = [0x2c, 0x7f, 0xd4];

/// `over` laid on `under` with `alpha` of 255 of it showing, rounded to
/// the nearest value, as a browser composites one color on another.
#[must_use]
pub const fn blend(under: Rgb, over: Rgb, alpha: u8) -> Rgb {
    [
        blend_channel(under[0], over[0], alpha),
        blend_channel(under[1], over[1], alpha),
        blend_channel(under[2], over[2], alpha),
    ]
}

/// One channel of [`blend`]: `(over * a + under * (255 - a)) / 255`,
/// rounded, with the division done as two shifts (exact for every input).
const fn blend_channel(under: u8, over: u8, alpha: u8) -> u8 {
    let a = alpha as u32;
    let v = over as u32 * a + under as u32 * (255 - a) + 128;
    ((v + (v >> 8)) >> 8) as u8
}

/// The color `per_mille` of 1000 of the way from `from` to `to`, rounded.
#[must_use]
pub const fn mix(from: Rgb, to: Rgb, per_mille: u32) -> Rgb {
    let t = if per_mille > 1000 { 1000 } else { per_mille as i32 };
    [mix_channel(from[0], to[0], t), mix_channel(from[1], to[1], t), mix_channel(from[2], to[2], t)]
}

/// One channel of [`mix`], rounded half up.
const fn mix_channel(from: u8, to: u8, per_mille: i32) -> u8 {
    let (a, b) = (from as i32, to as i32);
    ((a * (1000 - per_mille) + b * per_mille + 500) / 1000) as u8
}
