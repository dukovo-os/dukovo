// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the taskbar's glass is painted with ([`Glass`]), how much of it
//! `taskbar.transparency` leaves ([`Cover`]), and whether the words on it
//! are light or dark, so that they are read over any picture ([`read`]).
//!
//! The words are light where they are read so, dark where only dark ones
//! are, and where neither is, over a picture with both or one of a middle
//! shade, a soft shade lies behind them alone. "Read" is the contrast of
//! 4.5 to 1 that WCAG asks of words.

use dukui::shell::{BLUR_WHOLE, under_white};
use dukui::style::Color;

use crate::wallpaper::behind::Behind;

/// The least contrast that words are read with.
const READ: f64 = 4.5;

/// The transparency that the glass is made for: with less it closes, with
/// more it thins.
const BUILT: f32 = 25.0;

/// The transparency from which the blur falls too.
const SHARPER: u32 = 75;

/// How much stronger and lighter the window server's glass makes the colors
/// behind it, with all of its blur.
const SATURATES: f32 = 1.65;
const BRIGHTENS: f32 = 1.1;

/// The least steps in which the soft shade grows, of the whole.
const SHADES: u16 = 20;

/// How much of what the bar is painted with there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    /// How much of the solid ground lies under the glass, over the picture
    /// behind it, up to 1.
    pub solid: f32,
    /// How much of the glass's own shade, tint and light there is, up to 1.
    pub glass: f32,
    /// How much of the blur there is, in thousandths.
    pub blur: u32,
}

impl Cover {
    /// That of a bar which is `transparency` hundredths clear.
    #[must_use]
    pub fn of(transparency: u32) -> Cover {
        let whole = transparency.min(100);
        let clear = whole as f32;
        let blur = match whole {
            // Nothing shows through.
            0 => 0,
            clear if clear > SHARPER => BLUR_WHOLE * (100 - clear) / (100 - SHARPER),
            _ => BLUR_WHOLE,
        };
        Cover {
            solid: ((BUILT - clear) / BUILT).max(0.0),
            glass: ((100.0 - clear) / (100.0 - BUILT)).min(1.0),
            blur,
        }
    }
}

/// What the bar's glass is painted with, from the bottom to the top, each
/// color with its share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// The shade that white words need under them.
    pub shade: (Color, f32),
    /// The window color.
    pub tint: (Color, f32),
    /// The light: the white at the top and in the middle, and the black
    /// below the middle and at the bottom.
    pub shine: [f32; 4],
    /// The top and the bottom of the ground that lets nothing through.
    pub solid: [Color; 2],
}

impl Glass {
    /// That of the `light` theme or the dark one, in the window color
    /// `color`, as strong as the person chose it, up to 1.
    #[must_use]
    pub fn of(light: bool, (color, intensity): (Color, f64)) -> Glass {
        let (shade, tint, shine, solid) = if light {
            let shade = (Color::rgb8(8, 16, 28), 0.52);
            (shade, 0.55, [0.22, 0.06, 0.08, 0.04], ["#527db1", "#305a8f"])
        } else {
            let shade = (Color::rgb8(2, 6, 14), 0.72);
            (shade, 0.35, [0.12, 0.03, 0.10, 0.05], ["#0a1424", "#08101c"])
        };
        let tinted = |ground| under_white(Color::mix(Color::hex(ground), color, intensity as f32));
        Glass { shade, tint: (color, (intensity * tint) as f32), shine, solid: solid.map(tinted) }
    }

    /// What shows at `down` of the bar's height, from 0 to 1, of the
    /// `picture` that shows behind the glass.
    fn over(&self, cover: Cover, down: f32, picture: [f32; 3]) -> [f32; 3] {
        let [top, bottom] = self.solid.map(Color::srgb_channels);
        let solid = [0, 1, 2].map(|at| between(top[at], bottom[at], down));
        let mut seen = lay(picture, solid, cover.solid);
        for (color, share) in [self.shade, self.tint] {
            seen = lay(seen, color.srgb_channels(), share * cover.glass);
        }
        let [top, middle, below, bottom] = self.shine;
        if down <= 0.5 {
            lay(seen, [1.0; 3], between(top, middle, down * 2.0) * cover.glass)
        } else {
            lay(seen, [0.0; 3], between(below, bottom, down * 2.0 - 1.0) * cover.glass)
        }
    }
}

fn between(one: f32, other: f32, share: f32) -> f32 {
    one + (other - one) * share
}

/// `color` over `below`, of which it lets all but `share` through.
fn lay(below: [f32; 3], color: [f32; 3], share: f32) -> [f32; 3] {
    [0, 1, 2].map(|at| between(below[at], color[at], share))
}

/// How light `color` is, as WCAG reckons it.
fn luminance(color: [f32; 3]) -> f64 {
    let linear = color.map(|channel| {
        let channel = f64::from(channel);
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

/// The contrast of two colors, from 1 to 21.
fn contrast(one: [f32; 3], other: [f32; 3]) -> f64 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// What the words are drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// White.
    Light,
    /// Nearly black.
    Dark,
}

impl Ink {
    /// Its color.
    #[must_use]
    pub fn color(self) -> Color {
        match self {
            Ink::Light => Color::rgb8(255, 255, 255),
            Ink::Dark => Color::rgb8(11, 22, 38),
        }
    }

    /// The color of the shade that it is read on.
    #[must_use]
    pub fn shade(self) -> Color {
        match self {
            Ink::Light => Color::rgb8(4, 10, 20),
            Ink::Dark => Color::rgb8(255, 255, 255),
        }
    }
}

/// How words are drawn so that they are read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Read {
    /// In what.
    pub ink: Ink,
    /// How strong the soft shade behind them is, up to 1.
    pub shade: f32,
}

/// The picture behind the glass, from the darkest it can be to the lightest,
/// as the window server shows it with `blur` thousandths of its blur: with
/// more color, and lighter.
fn through(behind: &Behind, blur: u32) -> [[f32; 3]; 3] {
    let share = blur as f32 / BLUR_WHOLE as f32;
    let (strong, light) = (between(1.0, SATURATES, share), between(1.0, BRIGHTENS, share));
    let color = |color: [u8; 3]| color.map(|channel| f32::from(channel) / 255.0);
    let gray = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    // A channel is strongest where the rest of its color is weakest.
    let toned = |of: [f32; 3], beside: [f32; 3]| {
        let gray = gray(beside);
        of.map(|channel| (between(gray, channel, strong) * light).clamp(0.0, 1.0))
    };
    let [darkest, mean, lightest] = [behind.darkest, behind.mean, behind.lightest].map(color);
    [toned(darkest, lightest), toned(mean, mean), toned(lightest, darkest)]
}

/// How the words on the bar's `glass` are read, of which there is `cover`,
/// with the picture `behind` it. `plate` is the white of what they lie on
/// over the glass, from the top to the bottom.
#[must_use]
pub fn read(glass: &Glass, cover: Cover, behind: &Behind, plate: [f32; 4]) -> Read {
    let [top, middle, below, bottom] = plate;
    let white = |down: f32| {
        if down <= 0.5 {
            between(top, middle, down * 2.0)
        } else {
            between(below, bottom, down * 2.0 - 1.0)
        }
    };
    // In tenths of the bar, whose words reach from near its top to near its
    // bottom. Those on a plate are in the middle of it.
    let seen = |picture: [f32; 3]| {
        let on_plate = (3_u8..=7).map(|tenth| white(f32::from(tenth) / 10.0));
        (1_u8..=9).flat_map(move |tenth| {
            let bar = glass.over(cover, f32::from(tenth) / 10.0, picture);
            on_plate.clone().map(move |white| lay(bar, [1.0; 3], white))
        })
    };
    let [darkest, mean, lightest] = through(behind, cover.blur);
    // The worst that an ink meets.
    let worst = |ink: Ink, share: f32| {
        let (on, ink, shade) = match ink {
            Ink::Light => (lightest, ink.color(), ink.shade()),
            Ink::Dark => (darkest, ink.color(), ink.shade()),
        };
        let (ink, shade) = (ink.srgb_channels(), shade.srgb_channels());
        seen(on).map(|on| contrast(lay(on, shade, share), ink)).fold(f64::MAX, f64::min)
    };
    for ink in [Ink::Light, Ink::Dark] {
        if worst(ink, 0.0) >= READ {
            return Read { ink, shade: 0.0 };
        }
    }
    let apart = |ink: Ink| {
        let on = lay(glass.over(cover, 0.5, mean), [1.0; 3], middle);
        contrast(on, ink.color().srgb_channels())
    };
    let ink = if apart(Ink::Dark) > apart(Ink::Light) { Ink::Dark } else { Ink::Light };
    let mut shares = (1..=SHADES).map(|step| f32::from(step) / f32::from(SHADES));
    let shade = shares.find(|&share| worst(ink, share) >= READ).unwrap_or(1.0);
    Read { ink, shade }
}

#[cfg(test)]
mod tests {
    use settings_file::desktop::Edge;

    use super::*;
    use crate::wallpaper::behind::Strips;

    /// The colors of the pixels at the left and at the right of a picture.
    const PICTURES: [[[u8; 3]; 2]; 4] = [
        [[0; 3], [0; 3]],
        [[255; 3], [255; 3]],
        [[0; 3], [255; 3]],
        [[120, 130, 120], [130, 120, 130]],
    ];

    const PLAIN: [f32; 4] = [0.0; 4];
    const PLATE: [f32; 4] = [0.45, 0.18, 0.10, 0.28];

    /// The strip under a bar of a picture of the two `colors`.
    fn behind([left, right]: [[u8; 3]; 2]) -> Behind {
        let pixel = |[r, g, b]: [u8; 3]| [b, g, r, 255];
        let row: Vec<u8> = (0..64).flat_map(|x| pixel(if x < 32 { left } else { right })).collect();
        Strips::of(&row.repeat(64), (64, 64), 1.0).under(Edge::Bottom, 40)
    }

    #[test]
    fn words_are_read_over_any_picture_at_any_transparency() {
        for (light, plate) in [(false, PLAIN), (true, PLAIN), (false, PLATE), (true, PLATE)] {
            let glass = Glass::of(light, (Color::rgb8(60, 110, 180), 0.5));
            for (picture, transparency) in
                PICTURES.iter().flat_map(|picture| [0, 25, 60, 100].map(|clear| (picture, clear)))
            {
                let cover = Cover::of(transparency);
                let behind = behind(*picture);
                let read = read(&glass, cover, &behind, plate);
                // Each pixel as the glass shows it, sharp or blurred with
                // the other.
                let mixed = [0, 1, 2].map(|at| u8::midpoint(picture[0][at], picture[1][at]));
                for pixel in [picture[0], picture[1], mixed] {
                    let one = Behind { darkest: pixel, lightest: pixel, mean: pixel };
                    let [shown, _, _] = through(&one, cover.blur);
                    for down in [0.3, 0.5, 0.7] {
                        let white = match down {
                            down if down <= 0.5 => between(plate[0], plate[1], down * 2.0),
                            down => between(plate[2], plate[3], down * 2.0 - 1.0),
                        };
                        let under = lay(glass.over(cover, down, shown), [1.0; 3], white);
                        let under = lay(under, read.ink.shade().srgb_channels(), read.shade);
                        let reached = contrast(under, read.ink.color().srgb_channels());
                        assert!(
                            reached >= READ - 0.01,
                            "{reached} on {pixel:?} of {picture:?} at {transparency}, {read:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn words_are_read_on_a_bar_that_hides_over_any_window() {
        for (light, transparency) in
            [false, true].into_iter().flat_map(|light| [25, 60, 100].map(|clear| (light, clear)))
        {
            let glass = Glass::of(light, (Color::rgb8(60, 110, 180), 0.5));
            let cover = Cover::of(transparency);
            let read = read(&glass, cover, &Behind::ANYTHING, PLAIN);
            for pixel in [[0; 3], [255; 3], [128; 3]] {
                let one = Behind { darkest: pixel, lightest: pixel, mean: pixel };
                let [shown, _, _] = through(&one, cover.blur);
                for down in [0.3, 0.5, 0.7] {
                    let under = lay(
                        glass.over(cover, down, shown),
                        read.ink.shade().srgb_channels(),
                        read.shade,
                    );
                    let reached = contrast(under, read.ink.color().srgb_channels());
                    assert!(reached >= READ - 0.01, "{reached} at {transparency}, {read:?}");
                }
            }
        }
    }

    #[test]
    fn words_are_dark_over_a_light_picture_and_shaded_only_where_neither_is_read() {
        let glass = Glass::of(false, (Color::rgb8(60, 110, 180), 0.5));
        let over = |picture: usize, transparency| {
            read(&glass, Cover::of(transparency), &behind(PICTURES[picture]), PLAIN)
        };
        assert_eq!(over(0, 100), Read { ink: Ink::Light, shade: 0.0 });
        assert_eq!(over(1, 100), Read { ink: Ink::Dark, shade: 0.0 });
        assert!(over(2, 100).shade > 0.0);
        for picture in 0..PICTURES.len() {
            assert_eq!(over(picture, 0), Read { ink: Ink::Light, shade: 0.0 }, "{picture}");
        }
    }

    #[test]
    fn a_solid_bar_looks_as_the_glass_does_over_the_solid_ground_whatever_is_behind_it() {
        for light in [false, true] {
            let glass = Glass::of(light, (Color::rgb8(29, 78, 148), 0.42));
            for down in [0.0, 0.3, 0.7, 1.0] {
                let [top, bottom] = glass.solid.map(Color::srgb_channels);
                let ground = [0, 1, 2].map(|at| between(top[at], bottom[at], down));
                let built = glass.over(Cover::of(25), down, ground);
                for picture in [[0.0; 3], [1.0; 3]] {
                    let solid = glass.over(Cover::of(0), down, picture);
                    let near = |(a, b): (&f32, &f32)| (a - b).abs() < 0.001;
                    assert!(solid.iter().zip(&built).all(near), "{solid:?} is not {built:?}");
                }
            }
        }
    }

    #[test]
    fn the_glass_is_as_built_at_a_quarter_closes_below_and_thins_above() {
        let of = |clear| {
            let Cover { solid, glass, blur } = Cover::of(clear);
            (solid, glass, blur)
        };
        assert_eq!(of(25), (0.0, 1.0, 1000));
        assert_eq!(of(0), (1.0, 1.0, 0));
        assert_eq!(of(75), (0.0, 1.0 / 3.0, 1000));
        assert_eq!(of(90).2, 400);
        assert_eq!(of(100), (0.0, 0.0, 0));
    }
}
