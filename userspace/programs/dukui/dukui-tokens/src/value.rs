// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a token holds: a color, a size, a duration, the families of a
//! font, a shadow or the curve of motion.
//!
//! The same values are written in a theme file's TOML and in the compact
//! form. Both readers check the ranges here, so a value that came from
//! either is one an app can draw with.

use std::fmt::{self, Write as _};

/// The largest size, in logical pixels, a token holds.
pub const SIZE_MOST: u32 = 4096;

/// The longest duration, in milliseconds, a token holds.
pub const DURATION_MOST: u32 = 10_000;

/// How many layers a shadow has at the most.
pub const LAYERS_MOST: usize = 8;

/// How far a shadow layer reaches, in logical pixels, in any direction.
pub const REACH_MOST: i32 = 512;

/// How many families a font token names at the most.
pub const FAMILIES_MOST: usize = 8;

/// How many bytes a family's name has at the most.
pub const FAMILY_BYTES_MOST: usize = 64;

/// The sRGB color of a token, with how much it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// The red, 0 to 255.
    pub red: u8,
    /// The green.
    pub green: u8,
    /// The blue.
    pub blue: u8,
    /// How much of what is under it the color covers: 255 is all.
    pub alpha: u8,
}

impl Color {
    /// The color of `red`, `green` and `blue` that covers all.
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Color {
        Color { red, green, blue, alpha: 255 }
    }

    /// The color a person wrote as `#RRGGBB`, which covers all, or as
    /// `#RRGGBBAA`.
    pub fn written(text: &str) -> Option<Color> {
        let digits = text.strip_prefix('#')?;
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        let alpha = if digits.len() == 8 { byte(6)? } else { 255 };
        Some(Color { red: byte(0)?, green: byte(2)?, blue: byte(4)?, alpha })
    }
}

impl fmt::Display for Color {
    /// The color as the compact form has it: `#RRGGBBAA`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}{:02X}", self.red, self.green, self.blue, self.alpha)
    }
}

/// One layer of a shadow: a copy of the box's shape, moved, grown,
/// blurred and colored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    /// How far right of the box the layer lies.
    pub across: i32,
    /// How far below.
    pub down: i32,
    /// How far past its edge it fades out.
    pub blur: i32,
    /// How much larger than the box it is before it fades.
    pub spread: i32,
    /// Its color where it is darkest.
    pub color: Color,
}

impl Layer {
    /// Whether every length of the layer is one a shadow may have.
    pub fn is_sound(&self) -> bool {
        let reach = -REACH_MOST..=REACH_MOST;
        self.blur >= 0
            && [self.across, self.down, self.blur, self.spread].iter().all(|n| reach.contains(n))
    }
}

/// What kind of value a token holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A [`Color`].
    Color,
    /// A length in logical pixels.
    Size,
    /// A time in milliseconds.
    Duration,
    /// The families of a font, in the order they are tried.
    Families,
    /// A [`Layer`] for each part of a shadow, which may have none.
    Shadow,
    /// The control points of a cubic Bezier curve of motion.
    Ease,
}

/// The value of a token.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A color.
    Color(Color),
    /// A length in logical pixels.
    Size(u32),
    /// A time in milliseconds.
    Duration(u32),
    /// The names of font families.
    Families(Vec<String>),
    /// The layers of a shadow, the lowest first.
    Shadow(Vec<Layer>),
    /// The curve's two inner control points, `x1 y1 x2 y2`, as CSS's
    /// `cubic-bezier` takes them.
    Ease([f32; 4]),
}

impl Value {
    /// The kind of value this is.
    pub fn kind(&self) -> Kind {
        match self {
            Value::Color(_) => Kind::Color,
            Value::Size(_) => Kind::Size,
            Value::Duration(_) => Kind::Duration,
            Value::Families(_) => Kind::Families,
            Value::Shadow(_) => Kind::Shadow,
            Value::Ease(_) => Kind::Ease,
        }
    }

    /// Whether the value is one an app may draw with: within the ranges
    /// above.
    pub fn is_sound(&self) -> bool {
        match self {
            Value::Color(_) => true,
            Value::Size(size) => *size <= SIZE_MOST,
            Value::Duration(ms) => *ms <= DURATION_MOST,
            Value::Families(names) => {
                (1..=FAMILIES_MOST).contains(&names.len()) && names.iter().all(|n| is_family(n))
            }
            Value::Shadow(layers) => {
                layers.len() <= LAYERS_MOST && layers.iter().all(Layer::is_sound)
            }
            Value::Ease([x1, y1, x2, y2]) => {
                [x1, x2].iter().all(|x| (0.0..=1.0).contains(*x))
                    && [y1, y2].iter().all(|y| (-4.0..=4.0).contains(*y))
            }
        }
    }
}

/// Whether `name` can be a family's name in a token: letters, digits
/// and a few marks, with no comma, quote or backslash to confuse the
/// compact form.
fn is_family(name: &str) -> bool {
    let sound = |letter: char| letter.is_alphanumeric() || " -_.+".contains(letter);
    !name.is_empty()
        && name.len() <= FAMILY_BYTES_MOST
        && name.trim() == name
        && name.chars().all(sound)
}

impl fmt::Display for Value {
    /// The value as the compact form has it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Color(color) => write!(f, "{color}"),
            Value::Size(size) => write!(f, "{size}px"),
            Value::Duration(ms) => write!(f, "{ms}ms"),
            Value::Families(names) => write!(f, "\"{}\"", names.join(", ")),
            Value::Shadow(layers) => {
                f.write_str("shadow(")?;
                for (at, layer) in layers.iter().enumerate() {
                    if at > 0 {
                        f.write_str("; ")?;
                    }
                    let Layer { across, down, blur, spread, color } = layer;
                    write!(f, "{across} {down} {blur} {spread} {color}")?;
                }
                f.write_char(')')
            }
            Value::Ease([x1, y1, x2, y2]) => write!(f, "ease({x1} {y1} {x2} {y2})"),
        }
    }
}

/// The value the compact form's `text` writes, or why it is none.
///
/// # Errors
///
/// What is wrong with `text`, as a phrase: its kind is not one of a
/// version this library knows, or a part of the value is not one.
pub fn parse(text: &str) -> Result<Value, String> {
    let value = if text.starts_with('#') {
        let color = Some(text).filter(|text| text.len() == 9).and_then(Color::written);
        Value::Color(color.ok_or("a color is #RRGGBBAA")?)
    } else if let Some(size) = text.strip_suffix("px") {
        Value::Size(whole(size)?)
    } else if let Some(ms) = text.strip_suffix("ms") {
        Value::Duration(whole(ms)?)
    } else if let Some(names) = text.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        Value::Families(names.split(',').map(|name| name.trim().to_owned()).collect())
    } else if let Some(layers) = text.strip_prefix("shadow(").and_then(|r| r.strip_suffix(')')) {
        Value::Shadow(layers_of(layers)?)
    } else if let Some(points) = text.strip_prefix("ease(").and_then(|r| r.strip_suffix(')')) {
        Value::Ease(points_of(points)?)
    } else {
        return Err("a value of a kind this version does not know".into());
    };
    if value.is_sound() { Ok(value) } else { Err("a value out of its range".into()) }
}

/// A whole number of at least 0, written with digits alone.
fn whole(text: &str) -> Result<u32, String> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten().ok_or_else(|| "a size or a time is digits".into())
}

/// The layers of a shadow, as `across down blur spread #RRGGBBAA`
/// separated by semicolons.
fn layers_of(text: &str) -> Result<Vec<Layer>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut layers = Vec::new();
    for part in text.split(';') {
        let words: Vec<&str> = part.split_whitespace().collect();
        let [across, down, blur, spread, color] = words[..] else {
            return Err("a shadow's layer is across, down, blur, spread and a color".into());
        };
        let number = |word: &str| word.parse::<i32>().map_err(|_| "a shadow's length is a number");
        let color = Some(color).filter(|color| color.len() == 9).and_then(Color::written);
        let color = color.ok_or("a shadow's color is #RRGGBBAA")?;
        let (across, down, blur, spread) =
            (number(across)?, number(down)?, number(blur)?, number(spread)?);
        layers.push(Layer { across, down, blur, spread, color });
    }
    Ok(layers)
}

/// The four numbers of a curve.
fn points_of(text: &str) -> Result<[f32; 4], String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let [x1, y1, x2, y2] = words[..] else {
        return Err("a curve is four numbers".into());
    };
    let point = |word: &str| word.parse::<f32>().ok().filter(|point| point.is_finite());
    let points = [point(x1), point(y1), point(x2), point(y2)];
    let [Some(x1), Some(y1), Some(x2), Some(y2)] = points else {
        return Err("a curve is four numbers".into());
    };
    Ok([x1, y1, x2, y2])
}
