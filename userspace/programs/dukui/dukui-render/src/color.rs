// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colors that know their space (section 15.6 of the DukUI design): sRGB,
//! Display P3 and extended linear sRGB, their conversions through CSS
//! Color 4's matrices and Oklab, mixing, and the text form apps and scripts
//! exchange.
//!
//! The renderer reads a color through `Color::to_standard`, which gives the
//! sRGB values of a standard window. If a color looks wrong on screen, check
//! that function first, then the gamut mapping in `convert`.

mod convert;
mod text;

use std::hash::{Hash, Hasher};

use convert::{Space, Vec3};
pub use text::ColorError;

/// Names the space a mix or a gradient blends its colors in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorSpace {
    /// sRGB's encoded values.
    Srgb,
    /// sRGB's primaries in linear light.
    LinearSrgb,
    /// Oklab, where an even step looks even.
    #[default]
    Oklab,
    /// Display P3's encoded values.
    DisplayP3,
}

impl ColorSpace {
    fn space(self) -> Space {
        match self {
            Self::Srgb => Space::Srgb,
            Self::LinearSrgb => Space::LinearSrgb,
            Self::Oklab => Space::Oklab,
            Self::DisplayP3 => Space::DisplayP3,
        }
    }
}

/// Holds a color and its opacity, in sRGB, Display P3 or extended linear sRGB.
///
/// A color made in Oklch is stored as the sRGB color it names when that is
/// inside sRGB, otherwise as the Display P3 color, brought inside Display P3
/// by gamut mapping when it is outside that too.
///
/// ```
/// use dukui_render::color::Color;
///
/// const BLUE: Color = Color::hex("#1e90ff");
/// assert_eq!(BLUE, Color::rgb8(30, 144, 255));
/// assert_eq!(BLUE.to_string(), "#1e90ff");
/// ```
///
/// A literal `hex` cannot read stops the build, with the reason:
///
/// ```compile_fail
/// use dukui_render::color::Color;
/// const BAD: Color = Color::hex("#1e90fg");
/// ```
///
/// ```compile_fail
/// use dukui_render::color::Color;
/// const BAD: Color = Color::hex("#1e90f");
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    space: Space,
    channels: [f32; 3],
    alpha: f32,
}

/// So that a color can be part of a backdrop's key. Colors that are equal
/// hash alike.
impl Hash for Color {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Adding 0 makes one zero of the two there are.
        let bits = |part: f32| (part + 0.0).to_bits();
        self.space.hash(state);
        self.channels.map(bits).hash(state);
        bits(self.alpha).hash(state);
    }
}

impl Color {
    /// An opaque sRGB color from channels in 0 to 1.
    #[must_use]
    pub const fn srgb(red: f32, green: f32, blue: f32) -> Self {
        Self { space: Space::Srgb, channels: [red, green, blue], alpha: 1.0 }
    }

    /// An opaque sRGB color from 8-bit channels.
    #[must_use]
    pub const fn rgb8(red: u8, green: u8, blue: u8) -> Self {
        Self::srgb(red as f32 / 255.0, green as f32 / 255.0, blue as f32 / 255.0)
    }

    /// An sRGB color from `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
    ///
    /// A literal that is not one of those fails to compile in a constant,
    /// and panics with the reason elsewhere; use [`Color::parse`] for text
    /// read at run time.
    ///
    /// # Panics
    ///
    /// When `literal` is not a hex color.
    #[must_use]
    pub const fn hex(literal: &str) -> Self {
        match text::parse_hex(literal) {
            Ok(color) => color,
            Err(ColorError::HexLength { .. }) => {
                panic!("a hex color has 3, 4, 6 or 8 digits after the #")
            }
            Err(ColorError::HexDigit { .. }) => {
                panic!("a hex color has a character that is not a hex digit")
            }
            Err(_) => panic!("a hex color starts with #"),
        }
    }

    /// An opaque Display P3 color from channels in 0 to 1.
    #[must_use]
    pub const fn display_p3(red: f32, green: f32, blue: f32) -> Self {
        Self { space: Space::DisplayP3, channels: [red, green, blue], alpha: 1.0 }
    }

    /// An opaque extended linear sRGB color; channels above 1.0 are brighter
    /// than the display's white.
    #[must_use]
    pub const fn linear(red: f32, green: f32, blue: f32) -> Self {
        Self { space: Space::LinearSrgb, channels: [red, green, blue], alpha: 1.0 }
    }

    /// An opaque color from Oklch: lightness (0 to 1), chroma (about 0 to
    /// 0.4) and hue in degrees.
    #[must_use]
    pub fn oklch(lightness: f32, chroma: f32, hue_degrees: f32) -> Self {
        let hue = f64::from(hue_degrees) * (core::f64::consts::PI / 180.0);
        let chroma = f64::from(chroma);
        let lab = [f64::from(lightness), chroma * libm::cos(hue), chroma * libm::sin(hue)];
        Self::from_coordinates(Space::Oklab, lab, 1.0)
    }

    /// Reads a color from text: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`,
    /// `rgb()`, `oklch()` and `color()` with `srgb`, `display-p3` or
    /// `srgb-linear`, as CSS Color 4 writes them, and nothing else.
    ///
    /// # Errors
    ///
    /// [`ColorError`] names the part of the text that is wrong.
    pub fn parse(text: &str) -> Result<Self, ColorError> {
        text::parse(text)
    }

    /// The color with its opacity set to `alpha`, held between 0 and 1.
    #[must_use]
    pub fn with_alpha(self, alpha: f32) -> Self {
        Self { alpha: alpha.clamp(0.0, 1.0), ..self }
    }

    /// The opacity, 0 (clear) to 1 (opaque).
    #[must_use]
    pub const fn alpha(self) -> f32 {
        self.alpha
    }

    /// The color's red, green and blue as an sRGB display shows them, 0 to
    /// 1, with a color wider than sRGB brought inside it as the renderer
    /// does.
    #[must_use]
    pub fn srgb_channels(self) -> [f32; 3] {
        let [red, green, blue, _] = self.to_standard();
        [red, green, blue]
    }

    /// How far apart in lightness this color and `other` are to the eye:
    /// WCAG 2.2's contrast ratio, from 1 for two that are alike to 21 for
    /// black and white, whichever comes first. Words are read from 4.5 on,
    /// large words and the parts of a picture that tell something from 3 on,
    /// which a test can hold an app's own colors to:
    ///
    /// ```
    /// use dukui_render::color::Color;
    ///
    /// let (grass, berry) = (Color::hex("#1F3B24"), Color::hex("#F06A5D"));
    /// assert!(berry.contrast(grass) >= 3.0);
    /// ```
    ///
    /// The opacity of neither counts: for a color that lets another through,
    /// ask of the [`Color::mix`] that shows.
    #[must_use]
    pub fn contrast(self, other: Self) -> f64 {
        let (one, other) = (self.brightness(), other.brightness());
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    /// WCAG 2.2's relative luminance, 0 for black to 1 for white.
    fn brightness(self) -> f64 {
        let linear = |channel: f32| {
            let channel = f64::from(channel);
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                libm::pow((channel + 0.055) / 1.055, 2.4)
            }
        };
        let [red, green, blue] = self.srgb_channels().map(linear);
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    /// The mix of two colors in Oklab, `t` of the way from `a` to `b`.
    #[must_use]
    pub fn mix(a: Self, b: Self, t: f32) -> Self {
        Self::mix_in(a, b, t, ColorSpace::Oklab)
    }

    /// The mix of two colors blended in `space`, `t` of the way from `a`
    /// to `b`. The colors blend premultiplied by their opacity, as CSS
    /// Color 4 does, so a clear color adds no hue.
    #[must_use]
    pub fn mix_in(a: Self, b: Self, t: f32, space: ColorSpace) -> Self {
        let space = space.space();
        let t = f64::from(t);
        let (a_alpha, b_alpha) = (f64::from(a.alpha), f64::from(b.alpha));
        let alpha = a_alpha + (b_alpha - a_alpha) * t;
        let (from, to) = (a.coordinates_in(space), b.coordinates_in(space));
        let blended = |i: usize| {
            let premultiplied = from[i] * a_alpha + (to[i] * b_alpha - from[i] * a_alpha) * t;
            if alpha > 0.0 { premultiplied / alpha } else { from[i] + (to[i] - from[i]) * t }
        };
        Self::from_coordinates(space, [blended(0), blended(1), blended(2)], alpha as f32)
    }

    fn coordinates_in(self, space: Space) -> Vec3 {
        convert::convert(self.space, space, self.channels.map(f64::from))
    }

    /// A color from coordinates in `space`; Oklab coordinates are stored in
    /// the narrowest of sRGB and Display P3 that holds them.
    fn from_coordinates(space: Space, v: Vec3, alpha: f32) -> Self {
        let [r, g, b] = v;
        if space != Space::Oklab {
            return Self { space, channels: [r as f32, g as f32, b as f32], alpha };
        }
        let in_srgb = convert::convert(Space::Oklab, Space::Srgb, v);
        let (space, encoded) = if convert::in_gamut(in_srgb) {
            (Space::Srgb, in_srgb.map(|c| c.clamp(0.0, 1.0)))
        } else {
            let in_p3 = convert::convert(Space::Oklab, Space::DisplayP3, v);
            let encoded = if convert::in_gamut(in_p3) {
                in_p3.map(|c| c.clamp(0.0, 1.0))
            } else {
                convert::map_into_gamut(v, Space::DisplayP3)
            };
            (Space::DisplayP3, encoded)
        };
        Self { space, channels: encoded.map(|c| c as f32), alpha }
    }

    /// The color in a standard window: sRGB values in 0 to 1 and the opacity,
    /// not premultiplied.
    ///
    /// A color brighter than white (a relative luminance `Y` above 1) is
    /// tone-mapped with `1 - (1 - c / peak) / Y` for each linear channel
    /// `c`, where `peak` is the largest channel. Dividing by `peak` keeps the
    /// channels' ratios and puts the largest at 1, which is inside sRGB, and
    /// the one affine step on every channel keeps the hue; the blend toward
    /// white by `1 - 1 / Y` grows with `Y`, so brighter colors approach white
    /// smoothly, and a gray at `Y` of 1 maps to 1. Dividing by `Y` alone would
    /// give every colored highlight the lightness of white, where the only
    /// color inside sRGB is white itself, and CSS Color 4's gamut mapping
    /// would turn it white. The test is on luminance, not on a channel, so a
    /// wide-gamut color such as Display P3 red (a channel above 1 in sRGB,
    /// `Y` below 1) goes to the gamut mapping, which brings a color wider
    /// than sRGB inside it by reducing Oklch chroma, never by clipping each
    /// channel. A saturated color whose `Y` crosses 1 changes treatment
    /// there, so a gradient across that line has a step in it.
    #[must_use]
    pub(crate) fn to_standard(self) -> [f32; 4] {
        let [r, g, b] = self.channels;
        if self.space == Space::Srgb && [r, g, b].iter().all(|c| (0.0..=1.0).contains(c)) {
            return [r, g, b, self.alpha];
        }
        let own = convert::convert(self.space, Space::LinearSrgb, [r, g, b].map(f64::from));
        let brightness = convert::luminance(own);
        let toned = if brightness > 1.0 {
            let peak = own.iter().copied().fold(f64::MIN_POSITIVE, f64::max);
            own.map(|c| 1.0 - (1.0 - c / peak) / brightness)
        } else {
            own
        };
        let in_srgb = convert::convert(Space::LinearSrgb, Space::Srgb, toned);
        let encoded = if convert::in_gamut(in_srgb) {
            in_srgb.map(|c| c.clamp(0.0, 1.0))
        } else {
            convert::map_into_gamut(
                convert::convert(Space::LinearSrgb, Space::Oklab, toned),
                Space::Srgb,
            )
        };
        [encoded[0] as f32, encoded[1] as f32, encoded[2] as f32, self.alpha]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, tolerance: f32) -> bool {
        (a - b).abs() <= tolerance
    }

    fn lab(color: Color) -> Vec3 {
        color.coordinates_in(Space::Oklab)
    }

    #[test]
    fn rgb8_and_hex_name_the_same_color() {
        assert_eq!(Color::hex("#1e90ff"), Color::rgb8(30, 144, 255));
        assert_eq!(Color::hex("#fff").alpha(), 1.0);
    }

    #[test]
    fn srgb_channels_are_what_a_display_shows() {
        assert_eq!(Color::rgb8(255, 0, 51).srgb_channels(), [1.0, 0.0, 0.2]);
        let inside = Color::display_p3(1.0, 0.0, 0.0).srgb_channels();
        assert!(inside.iter().all(|c| (0.0..=1.0).contains(c)));
    }

    #[test]
    fn oklch_inside_srgb_is_stored_as_srgb() {
        let color = Color::oklch(0.7, 0.1, 250.0);
        assert_eq!(color.space, Space::Srgb);
        assert!(color.channels.iter().all(|c| (0.0..=1.0).contains(c)));
    }

    #[test]
    fn oklch_past_srgb_is_stored_as_display_p3() {
        let p3 = Color::display_p3(1.0, 0.0, 0.0);
        let [l, a, b] = lab(p3);
        let color =
            Color::oklch(l as f32, libm::hypot(a, b) as f32, libm::atan2(b, a).to_degrees() as f32);
        assert_eq!(color.space, Space::DisplayP3);
        assert!(near(color.channels[0], 1.0, 1e-3) && near(color.channels[1], 0.0, 1e-3));
    }

    #[test]
    fn oklch_past_display_p3_is_mapped_into_it() {
        let color = Color::oklch(0.7, 0.4, 150.0);
        assert_eq!(color.space, Space::DisplayP3);
        assert!(color.channels.iter().all(|c| (0.0..=1.0).contains(c)));
    }

    #[test]
    fn an_oklab_mix_of_blue_and_yellow_stays_off_gray() {
        let middle = Color::mix(Color::srgb(0.0, 0.0, 1.0), Color::srgb(1.0, 1.0, 0.0), 0.5);
        let [_, a, b] = lab(middle);
        assert!(libm::hypot(a, b) > 0.05, "{a} {b}");
        let in_srgb = Color::mix_in(
            Color::srgb(0.0, 0.0, 1.0),
            Color::srgb(1.0, 1.0, 0.0),
            0.5,
            ColorSpace::Srgb,
        );
        let [_, a, b] = lab(in_srgb);
        assert!(libm::hypot(a, b) < 0.03, "sRGB's midpoint is the gray the Oklab mix avoids");
    }

    #[test]
    fn contrast_goes_from_one_to_twenty_one_and_leaves_opacity_out() {
        let (black, white) = (Color::rgb8(0, 0, 0), Color::rgb8(255, 255, 255));
        assert!((black.contrast(white) - 21.0).abs() < 1e-9);
        assert_eq!(white.contrast(black), black.contrast(white));
        assert_eq!(white.contrast(white.with_alpha(0.1)), 1.0);
        // WCAG's own example of a gray that is just read on white.
        let ratio = Color::rgb8(0x76, 0x76, 0x76).contrast(white);
        assert!((ratio - 4.54).abs() < 0.01, "{ratio}");
    }

    #[test]
    fn mixing_endpoints_gives_the_endpoints() {
        let (a, b) = (Color::rgb8(30, 144, 255), Color::rgb8(250, 200, 10).with_alpha(0.5));
        for space in
            [ColorSpace::Srgb, ColorSpace::LinearSrgb, ColorSpace::Oklab, ColorSpace::DisplayP3]
        {
            let start = Color::mix_in(a, b, 0.0, space).to_standard();
            let end = Color::mix_in(a, b, 1.0, space).to_standard();
            for i in 0..4 {
                assert!(near(start[i], a.to_standard()[i], 1e-5), "{space:?}");
                assert!(near(end[i], b.to_standard()[i], 1e-5), "{space:?}");
            }
        }
    }

    #[test]
    fn a_clear_color_adds_no_hue_to_a_mix() {
        let clear = Color::srgb(1.0, 0.0, 0.0).with_alpha(0.0);
        let mixed = Color::mix_in(clear, Color::srgb(0.0, 0.0, 1.0), 0.5, ColorSpace::Srgb);
        assert_eq!(mixed.channels, [0.0, 0.0, 1.0]);
        assert_eq!(mixed.alpha, 0.5);
    }

    #[test]
    fn a_standard_color_passes_through_unchanged() {
        let color = Color::rgb8(30, 144, 255).with_alpha(0.25);
        assert_eq!(color.to_standard(), [30.0 / 255.0, 144.0 / 255.0, 1.0, 0.25]);
    }

    #[test]
    fn white_and_black_in_any_space_are_white_and_black() {
        for color in [Color::display_p3(1.0, 1.0, 1.0), Color::linear(1.0, 1.0, 1.0)] {
            assert!(color.to_standard()[..3].iter().all(|c| near(*c, 1.0, 1e-6)));
        }
        assert_eq!(Color::linear(0.0, 0.0, 0.0).to_standard(), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn display_p3_red_is_mapped_inside_srgb_keeping_its_hue() {
        let p3 = Color::display_p3(1.0, 0.0, 0.0);
        let standard = p3.to_standard();
        assert!(standard[..3].iter().all(|c| (0.0..=1.0).contains(c)));
        let mapped = Color::srgb(standard[0], standard[1], standard[2]);
        let (before, after) = (lab(p3), lab(mapped));
        let hue = |l: Vec3| libm::atan2(l[2], l[1]);
        assert!((hue(before) - hue(after)).abs() < 1e-3);
        // Clipping each channel would give (1, 0, 0) with a different hue.
        assert!(standard[1] > 0.0 || standard[2] > 0.0);
    }

    #[test]
    fn brighter_than_white_keeps_its_hue_and_approaches_white() {
        let hue_order = |c: [f32; 4]| (c[0] > c[1], c[1] > c[2]);
        let dim = Color::linear(1.0, 0.5, 0.25).to_standard();
        let bright = Color::linear(4.0, 2.0, 1.0).to_standard();
        let brighter = Color::linear(400.0, 200.0, 100.0).to_standard();
        assert_eq!(hue_order(bright), hue_order(dim));
        assert!(bright[0] <= 1.0 && brighter[1] > bright[1] && brighter[2] > bright[2]);
        assert!(brighter[..3].iter().all(|c| *c > 0.95));
        assert_eq!(Color::linear(1.0, 1.0, 1.0).to_standard()[..3], [1.0, 1.0, 1.0]);
    }
}
