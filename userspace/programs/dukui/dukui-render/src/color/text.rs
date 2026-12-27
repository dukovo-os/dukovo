// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The CSS Color 4 text of section 15.6: the reader behind `Color::parse`
//! and the one canonical writer behind `Display`.
//!
//! The reader takes `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()` and
//! `oklch()` in CSS's space-separated syntax, and `color()` with `srgb`,
//! `display-p3` or `srgb-linear`. It takes nothing else, so every language
//! reads the same set.

use core::fmt;

use serde::de::{Deserialize, Deserializer, Error, Visitor};
use serde::ser::{Serialize, Serializer};

use super::{Color, Space};

/// Says why a text is not a color: which part of it is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorError {
    /// The text is empty.
    Empty,
    /// The text is none of the forms DukUI reads.
    UnknownForm,
    /// A hex color has a number of digits other than 3, 4, 6 or 8.
    HexLength {
        /// The digits found after the `#`.
        digits: usize,
    },
    /// A hex color has a character that is not a hex digit.
    HexDigit {
        /// The byte offset of the character in the text.
        index: usize,
    },
    /// A function's closing parenthesis is missing.
    MissingClose,
    /// A function has the wrong number of channels.
    ChannelCount {
        /// How many the form takes.
        expected: usize,
        /// How many the text has.
        found: usize,
    },
    /// The space named in `color()` is not `srgb`, `display-p3` or `srgb-linear`.
    UnknownSpace,
    /// A part of a function is not a number of the kind the form takes.
    BadNumber {
        /// Which part: `red`, `green`, `blue`, `lightness`, `chroma`, `hue`
        /// or `alpha`.
        part: &'static str,
    },
}

impl fmt::Display for ColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the color text is empty"),
            Self::UnknownForm => f.write_str(
                "the color is not one of #rrggbb, #rrggbbaa, #rgb, #rgba, rgb(), oklch() or color()",
            ),
            Self::HexLength { digits } => {
                write!(f, "a hex color has 3, 4, 6 or 8 digits, not {digits}")
            }
            Self::HexDigit { index } => write!(f, "byte {index} of the hex color is not a hex digit"),
            Self::MissingClose => f.write_str("the color function has no closing parenthesis"),
            Self::ChannelCount { expected, found } => {
                write!(f, "the color function takes {expected} channels, not {found}")
            }
            Self::UnknownSpace => {
                f.write_str("color() names a space other than srgb, display-p3 or srgb-linear")
            }
            Self::BadNumber { part } => write!(f, "the {part} of the color is not a valid number"),
        }
    }
}

impl core::error::Error for ColorError {}

const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Reads the digits at `from..from + width`, doubling a one-digit channel.
const fn hex_channel(bytes: &[u8], from: usize, width: usize) -> Result<u8, ColorError> {
    let Some(high) = hex_value(bytes[from]) else {
        return Err(ColorError::HexDigit { index: from });
    };
    if width == 1 {
        return Ok(high * 17);
    }
    let Some(low) = hex_value(bytes[from + 1]) else {
        return Err(ColorError::HexDigit { index: from + 1 });
    };
    Ok(high * 16 + low)
}

/// Reads `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`; usable in constants.
pub(super) const fn parse_hex(text: &str) -> Result<Color, ColorError> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes[0] != b'#' {
        return Err(ColorError::UnknownForm);
    }
    let digits = bytes.len() - 1;
    let width = match digits {
        3 | 4 => 1,
        6 | 8 => 2,
        _ => return Err(ColorError::HexLength { digits }),
    };
    let red = match hex_channel(bytes, 1, width) {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    let green = match hex_channel(bytes, 1 + width, width) {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    let blue = match hex_channel(bytes, 1 + 2 * width, width) {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    let alpha = if digits == 3 || digits == 6 {
        255
    } else {
        match hex_channel(bytes, 1 + 3 * width, width) {
            Ok(v) => v,
            Err(e) => return Err(e),
        }
    };
    Ok(Color {
        space: Space::Srgb,
        channels: [red as f32 / 255.0, green as f32 / 255.0, blue as f32 / 255.0],
        alpha: alpha as f32 / 255.0,
    })
}

/// Reads a finite number, or a percentage as a fraction of `full`.
fn number(token: &str, part: &'static str, full: f32) -> Result<f32, ColorError> {
    let bad = ColorError::BadNumber { part };
    let (digits, scale) = match token.strip_suffix('%') {
        Some(rest) => (rest, full / 100.0),
        None => (token, 1.0),
    };
    let value: f32 = digits.parse().map_err(|_| bad)?;
    if !value.is_finite() {
        return Err(bad);
    }
    Ok(value * scale)
}

fn alpha(text: Option<&str>) -> Result<f32, ColorError> {
    match text {
        None => Ok(1.0),
        Some(token) => Ok(number(token.trim(), "alpha", 1.0)?.clamp(0.0, 1.0)),
    }
}

fn channels<const N: usize>(text: &str) -> Result<[&str; N], ColorError> {
    let found: Vec<&str> = text.split_ascii_whitespace().collect();
    <[&str; N]>::try_from(found.as_slice())
        .map_err(|_| ColorError::ChannelCount { expected: N, found: found.len() })
}

fn parse_rgb(inner: &str) -> Result<Color, ColorError> {
    let (head, tail) = split_alpha(inner);
    let [r, g, b] = channels(head)?;
    let channel = |token, part| Ok(number(token, part, 255.0)? / 255.0);
    let (r, g, b): (f32, f32, f32) =
        (channel(r, "red")?, channel(g, "green")?, channel(b, "blue")?);
    Ok(Color::srgb(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
        .with_alpha(alpha(tail)?))
}

fn parse_oklch(inner: &str) -> Result<Color, ColorError> {
    let (head, tail) = split_alpha(inner);
    let [l, c, h] = channels(head)?;
    let lightness = number(l, "lightness", 1.0)?.max(0.0);
    let chroma = number(c, "chroma", 0.4)?.max(0.0);
    let hue = number(h.strip_suffix("deg").unwrap_or(h), "hue", 360.0)?;
    Ok(Color::oklch(lightness, chroma, hue).with_alpha(alpha(tail)?))
}

fn parse_color_function(inner: &str) -> Result<Color, ColorError> {
    let (head, tail) = split_alpha(inner);
    let [name, r, g, b] = channels(head)?;
    let space = if name.eq_ignore_ascii_case("srgb") {
        Space::Srgb
    } else if name.eq_ignore_ascii_case("display-p3") {
        Space::DisplayP3
    } else if name.eq_ignore_ascii_case("srgb-linear") {
        Space::LinearSrgb
    } else {
        return Err(ColorError::UnknownSpace);
    };
    let value = |token: &str, part| {
        let parsed: f32 = token.parse().map_err(|_| ColorError::BadNumber { part })?;
        if parsed.is_finite() { Ok(parsed) } else { Err(ColorError::BadNumber { part }) }
    };
    let channels = [value(r, "red")?, value(g, "green")?, value(b, "blue")?];
    Ok(Color { space, channels, alpha: 1.0 }.with_alpha(alpha(tail)?))
}

fn split_alpha(inner: &str) -> (&str, Option<&str>) {
    match inner.split_once('/') {
        Some((head, tail)) => (head, Some(tail)),
        None => (inner, None),
    }
}

/// Reads `text` as one of the forms of section 15.6.
pub(super) fn parse(text: &str) -> Result<Color, ColorError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ColorError::Empty);
    }
    if text.starts_with('#') {
        return parse_hex(text);
    }
    let Some((name, rest)) = text.split_once('(') else {
        return Err(ColorError::UnknownForm);
    };
    let name = name.trim_end();
    let known = ["rgb", "oklch", "color"].iter().any(|n| name.eq_ignore_ascii_case(n));
    if !known {
        return Err(ColorError::UnknownForm);
    }
    let Some(inner) = rest.strip_suffix(')') else {
        return Err(ColorError::MissingClose);
    };
    if name.eq_ignore_ascii_case("rgb") {
        parse_rgb(inner)
    } else if name.eq_ignore_ascii_case("oklch") {
        parse_oklch(inner)
    } else {
        parse_color_function(inner)
    }
}

/// The channel as an 8-bit value when it is exactly one.
fn eight_bits(value: f32) -> Option<u8> {
    if !(0.0..=1.0).contains(&value) {
        return None;
    }
    let byte = (value * 255.0).round() as u8; // In 0..=255 by the check above.
    (f32::from(byte) / 255.0 == value).then_some(byte)
}

/// Writes a channel so that it reads back: a value that CSS has no number
/// for becomes the one CSS calculations give it, 0 for NaN and the largest
/// number for an infinity.
fn write_number(f: &mut fmt::Formatter<'_>, value: f32) -> fmt::Result {
    let value = if value.is_nan() { 0.0 } else { value.clamp(f32::MIN, f32::MAX) };
    // Negative zero would print as "-0"; one canonical zero keeps texts equal.
    if value == 0.0 { f.write_str("0") } else { write!(f, "{value}") }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.channels;
        if self.space == Space::Srgb
            && let (Some(r), Some(g), Some(b), Some(a)) =
                (eight_bits(r), eight_bits(g), eight_bits(b), eight_bits(self.alpha))
        {
            write!(f, "#{r:02x}{g:02x}{b:02x}")?;
            return if a == 255 { Ok(()) } else { write!(f, "{a:02x}") };
        }
        let name = match self.space {
            Space::Srgb => "srgb",
            Space::DisplayP3 => "display-p3",
            _ => "srgb-linear",
        };
        write!(f, "color({name}")?;
        for channel in self.channels {
            f.write_str(" ")?;
            write_number(f, channel)?;
        }
        if self.alpha < 1.0 {
            f.write_str(" / ")?;
            write_number(f, self.alpha)?;
        }
        f.write_str(")")
    }
}

/// A color in a file or a message is its text, as [`Color::parse`] reads it.
impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Color, D::Error> {
        struct Text;

        impl Visitor<'_> for Text {
            type Value = Color;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a color, such as \"#1E90FF\"")
            }

            fn visit_str<E: Error>(self, text: &str) -> Result<Color, E> {
                parse(text).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(Text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_forms_read_the_same_color() {
        let expected = Color::rgb8(0x1e, 0x90, 0xff);
        assert_eq!(parse("#1e90ff"), Ok(expected));
        assert_eq!(parse("#1E90FF"), Ok(expected));
        assert_eq!(parse("#1e90ffff"), Ok(expected));
        assert_eq!(parse("#19f"), Ok(Color::rgb8(0x11, 0x99, 0xff)));
        assert_eq!(parse("#19f8").map(Color::alpha), Ok(f32::from(0x88_u8) / 255.0));
    }

    #[test]
    fn a_file_holds_a_color_as_its_text() {
        use serde::de::IntoDeserializer;
        use serde::de::value::{Error, StrDeserializer};

        let read = |text: &'static str| {
            let text: StrDeserializer<'_, Error> = text.into_deserializer();
            Color::deserialize(text)
        };
        assert_eq!(read("#1E90FF"), Ok(Color::rgb8(0x1e, 0x90, 0xff)));
        let wrong = read("#1E90F").unwrap_err().to_string();
        assert_eq!(wrong, parse("#1E90F").unwrap_err().to_string());
    }

    #[test]
    fn functions_read_css_color_4_values() {
        assert_eq!(parse("rgb(30 144 255)"), Ok(Color::rgb8(30, 144, 255)));
        assert_eq!(parse("RGB(30 144 255 / 50%)").map(Color::alpha), Ok(0.5));
        assert_eq!(parse("rgb(100% 0% 0%)"), Ok(Color::srgb(1.0, 0.0, 0.0)));
        assert_eq!(parse("color(display-p3 1 0.25 0.1)"), Ok(Color::display_p3(1.0, 0.25, 0.1)));
        assert_eq!(parse("color(srgb-linear 4 4 4)"), Ok(Color::linear(4.0, 4.0, 4.0)));
        assert_eq!(parse(" oklch(70% 0.15 250deg) "), Ok(Color::oklch(0.7, 0.15, 250.0)));
        assert_eq!(
            parse("oklch(0.7 0.15 250/0.5)"),
            Ok(Color::oklch(0.7, 0.15, 250.0).with_alpha(0.5))
        );
    }

    #[test]
    fn nothing_but_the_listed_forms_is_read() {
        for text in [
            "red",
            "hsl(210 100% 56%)",
            "lab(50 20 20)",
            "color-mix(in srgb, red, blue)",
            "currentcolor",
            "rgb(30, 144, 255)",
            "rgba(30 144 255)",
            "color(rec2020 1 0 0)x",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn errors_name_the_part_that_is_wrong() {
        assert_eq!(parse(""), Err(ColorError::Empty));
        assert_eq!(parse("#12"), Err(ColorError::HexLength { digits: 2 }));
        assert_eq!(parse("#1e90fg"), Err(ColorError::HexDigit { index: 6 }));
        assert_eq!(parse("rgb(1 2 3"), Err(ColorError::MissingClose));
        assert_eq!(parse("rgb(1 2)"), Err(ColorError::ChannelCount { expected: 3, found: 2 }));
        assert_eq!(parse("rgb(1 two 3)"), Err(ColorError::BadNumber { part: "green" }));
        assert_eq!(parse("oklch(0.5 0.1 inf)"), Err(ColorError::BadNumber { part: "hue" }));
        assert_eq!(parse("rgb(1 2 3 / x)"), Err(ColorError::BadNumber { part: "alpha" }));
        assert_eq!(parse("color(rec2020 1 0 0)"), Err(ColorError::UnknownSpace));
    }

    #[test]
    fn the_canonical_form_is_hex_when_eight_bits_hold_the_color() {
        assert_eq!(Color::rgb8(30, 144, 255).to_string(), "#1e90ff");
        assert_eq!(Color::rgb8(30, 144, 255).with_alpha(0.0).to_string(), "#1e90ff00");
        assert_eq!(Color::srgb(0.5, 0.5, 0.5).to_string(), "color(srgb 0.5 0.5 0.5)");
        assert_eq!(
            Color::display_p3(1.0, 0.25, 0.1).with_alpha(0.5).to_string(),
            "color(display-p3 1 0.25 0.1 / 0.5)"
        );
        assert_eq!(Color::linear(4.0, -0.0, 0.0).to_string(), "color(srgb-linear 4 0 0)");
    }

    #[test]
    fn written_colors_read_back_equal() {
        let colors = [
            Color::rgb8(1, 2, 3),
            Color::rgb8(255, 255, 255).with_alpha(128.0 / 255.0),
            Color::srgb(0.123_456_79, 0.2, 0.3).with_alpha(0.3),
            Color::display_p3(0.1, 0.25, 1.0),
            Color::linear(4.0, 0.5, 0.0).with_alpha(0.75),
            Color::oklch(0.7, 0.15, 250.0),
            Color::oklch(0.7, 0.3, 30.0),
        ];
        for color in colors {
            assert_eq!(parse(&color.to_string()), Ok(color), "{color}");
        }
    }
}
