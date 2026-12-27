// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A color as the chooser's field and bars have it, by hue, saturation and
//! brightness; what the screen reader calls it; and the nearest one that can
//! be read on a ground.

use dukui_render::color::Color;

use crate::Text;
use crate::controls::look::{LEAST_CONTRAST, apart};

/// A color by its hue, its saturation and its brightness, and how much it
/// lets through. It keeps the hue of a gray and both of black, which the
/// color itself has lost: the ring and the bars stay where the person put
/// them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shade {
    /// In degrees, from 0 up to 360.
    pub(super) hue: f64,
    /// From 0 for a gray to 1.
    pub(super) saturation: f64,
    /// From 0 for black to 1.
    pub(super) brightness: f64,
    /// From 0 for clear to 1.
    pub(super) alpha: f64,
}

impl Shade {
    /// The shade of `color`, as an sRGB display shows it.
    pub(super) fn of(color: Color) -> Shade {
        let [red, green, blue] = color.srgb_channels().map(f64::from);
        let most = red.max(green).max(blue);
        let span = most - red.min(green).min(blue);
        let sixth = if span <= 0.0 {
            0.0
        } else if most == red {
            ((green - blue) / span).rem_euclid(6.0)
        } else if most == green {
            (blue - red) / span + 2.0
        } else {
            (red - green) / span + 4.0
        };
        Shade {
            hue: sixth * 60.0,
            saturation: if most > 0.0 { span / most } else { 0.0 },
            brightness: most,
            alpha: f64::from(color.alpha()),
        }
    }

    /// The shade of `color`, with what a gray or black does not say taken
    /// from this one.
    pub(super) fn following(self, color: Color) -> Shade {
        let mut shade = Shade::of(color);
        if shade.saturation == 0.0 {
            shade.hue = self.hue;
        }
        if shade.brightness == 0.0 {
            shade.saturation = self.saturation;
        }
        shade
    }

    /// The color, in the eight bits a channel that its code has.
    pub(super) fn color(self) -> Color {
        let sixth = self.hue.rem_euclid(360.0) / 60.0;
        let channel = |shift: f64| {
            let place = (shift + sixth).rem_euclid(6.0);
            let away = place.min(4.0 - place).clamp(0.0, 1.0);
            let value = self.brightness * (1.0 - self.saturation * away);
            (value.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        let color = Color::rgb8(channel(5.0), channel(3.0), channel(1.0));
        let alpha = (self.alpha.clamp(0.0, 1.0) * 255.0).round() / 255.0;
        color.with_alpha(alpha as f32)
    }

    /// The pure color of its hue.
    pub(super) fn pure(self) -> Color {
        Shade { saturation: 1.0, brightness: 1.0, alpha: 1.0, ..self }.color()
    }
}

/// The largest difference between two channels of a color that still reads
/// as a gray, and the largest saturation: a dark color has little of the
/// first, and a light gray of a warm or a cold cast little of the second.
const GRAY_SPAN: f64 = 0.06;
const GRAY_SATURATION: f64 = 0.16;

/// From which lightness on a color is called light, and up to which dark,
/// of 100 for white.
const LIGHT: f64 = 72.0;
const DARK: f64 = 36.0;

/// What the screen reader calls `color`: the nearest name, and whether it is
/// a light or a dark one of it ("Blue, light").
pub(super) fn name(color: Color) -> Text {
    let shade = Shade::of(color);
    let lightness = lightness(color);
    if shade.saturation * shade.brightness < GRAY_SPAN || shade.saturation < GRAY_SATURATION {
        if lightness > 96.0 {
            return Text::message("dukui-color-white");
        }
        if lightness < 6.0 {
            return Text::message("dukui-color-black");
        }
        return in_light("dukui-color-gray", lightness);
    }
    in_light(hue_name(shade), lightness)
}

/// The name of a color that is no gray, by where its hue is on the wheel.
fn hue_name(shade: Shade) -> &'static str {
    match shade.hue {
        // A dark or a dull orange is what people call brown.
        hue if (12.0..42.0).contains(&hue)
            && (shade.brightness < 0.7 || shade.saturation < 0.45) =>
        {
            "dukui-color-brown"
        }
        hue if !(12.0..345.0).contains(&hue) => "dukui-color-red",
        hue if hue < 42.0 => "dukui-color-orange",
        hue if hue < 68.0 => "dukui-color-yellow",
        hue if hue < 153.0 => "dukui-color-green",
        hue if hue < 175.0 => "dukui-color-mint",
        hue if hue < 198.0 => "dukui-color-teal",
        hue if hue < 228.0 => "dukui-color-blue",
        // The full blue of a screen lies among the indigos, which have less
        // of it.
        hue if hue < 250.0 && shade.saturation > 0.75 => "dukui-color-blue",
        hue if hue < 260.0 => "dukui-color-indigo",
        hue if hue < 295.0 => "dukui-color-purple",
        _ => "dukui-color-pink",
    }
}

fn in_light(name: &'static str, lightness: f64) -> Text {
    let name = Text::message(name);
    if lightness >= LIGHT {
        Text::message("dukui-color-light").arg("color", name)
    } else if lightness <= DARK {
        Text::message("dukui-color-dark").arg("color", name)
    } else {
        name
    }
}

/// How light `color` is to the eye, from 0 for black to 100 for white: the
/// CIE's lightness, of its contrast with black, which tells its luminance.
fn lightness(color: Color) -> f64 {
    let luminance = color.contrast(Color::rgb8(0, 0, 0)) * 0.05 - 0.05;
    if luminance > 0.008_856 { 116.0 * luminance.cbrt() - 16.0 } else { 903.3 * luminance }
}

/// `color` as it shows on `ground`, which it may let through.
pub(super) fn over(color: Color, ground: Color) -> Color {
    let share = color.alpha();
    if share >= 1.0 {
        return color;
    }
    let (over, under) = (color.srgb_channels(), ground.srgb_channels());
    let [red, green, blue] = [0, 1, 2].map(|i| under[i] + (over[i] - under[i]) * share);
    Color::srgb(red, green, blue)
}

/// How well words in `color` read on `ground`: the contrast, and whether it
/// is enough.
pub(super) fn readable_on(color: Color, ground: Color) -> (f64, bool) {
    // Cut, not rounded, so that 4.46 is not said to be the 4.5 it lacks.
    let contrast = (over(color, ground).contrast(ground) * 10.0).floor() / 10.0;
    (contrast, contrast >= LEAST_CONTRAST)
}

/// The nearest color to `color` that words can be read in on `ground`:
/// lighter or darker, of the same hue, letting nothing through.
pub(super) fn nearest_readable(color: Color, ground: Color) -> Color {
    let shifted = apart(color.with_alpha(1.0), ground, LEAST_CONTRAST + 0.05);
    Shade::of(shifted).color()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Translations;
    use crate::style::{NamedColor, Scheme, Token};

    fn said(color: Color) -> String {
        let words = Translations::english().format(&name(color));
        words.replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn a_shade_gives_back_the_color_it_is_of() {
        for code in ["#5C8FCB", "#FFFFFF", "#000000", "#FF0000", "#00FF7F", "#123456", "#0000FF80"]
        {
            let color = Color::parse(code).expect("a color");
            assert_eq!(Shade::of(color).color(), color, "{code}");
        }
    }

    #[test]
    fn a_gray_and_black_keep_the_hue_that_the_person_was_at() {
        let blue = Shade::of(Color::rgb8(0x5C, 0x8F, 0xCB));
        let gray = blue.following(Color::rgb8(128, 128, 128));
        assert_eq!((gray.hue, gray.saturation), (blue.hue, 0.0));
        let black = blue.following(Color::rgb8(0, 0, 0));
        assert_eq!((black.hue, black.saturation), (blue.hue, blue.saturation));
    }

    /// The names are the theme's own, so each of its colors is heard by the
    /// name it has.
    #[test]
    fn the_themes_colors_are_called_by_their_names() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let tokens = crate::controls::golden::tokens(scheme);
            for named in NamedColor::ALL {
                let heard =
                    said(crate::window_tree::paint::color(tokens.color(Token::Label(named))));
                let first = heard.split(',').next().expect("a name");
                assert_eq!(first, format!("{named:?}"), "{scheme:?}");
            }
        }
    }

    #[test]
    fn a_color_is_called_by_its_nearest_name_and_its_lightness() {
        for (code, words) in [
            ("#5C8FCB", "Blue"),
            ("#A9C8EE", "Blue, light"),
            ("#10305A", "Blue, dark"),
            ("#0000FF", "Blue, dark"),
            ("#FFFFFF", "White"),
            ("#000000", "Black"),
            ("#808080", "Gray"),
            ("#FFFF00", "Yellow, light"),
            ("#5A2D0C", "Brown, dark"),
        ] {
            assert_eq!(said(Color::parse(code).expect("a color")), words, "{code}");
        }
    }

    #[test]
    fn the_nearest_readable_color_is_readable_and_keeps_its_hue() {
        let (dark, light) = (Color::rgb8(16, 24, 36), Color::rgb8(246, 248, 250));
        for ground in [dark, light] {
            for code in ["#5C8FCB", "#223344", "#FFEE88", "#808080", "#FF000040"] {
                let color = Color::parse(code).expect("a color");
                let near = nearest_readable(color, ground);
                assert!(readable_on(near, ground).1, "{code} on {ground}: {near}");
                assert_eq!(near.alpha(), 1.0);
            }
        }
        let blue = Color::rgb8(0x2C, 0x4F, 0x8B);
        let apart = (Shade::of(nearest_readable(blue, dark)).hue - Shade::of(blue).hue).abs();
        assert!(apart < 15.0, "{apart} degrees");
    }

    #[test]
    fn a_color_that_lets_the_ground_through_is_read_as_it_shows() {
        let ground = Color::rgb8(0, 0, 0);
        let half = Color::rgb8(255, 255, 255).with_alpha(0.5);
        assert!(readable_on(half, ground).0 < 6.0);
        assert!(!readable_on(half.with_alpha(0.2), ground).1);
    }
}
