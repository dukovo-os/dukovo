// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of each scheme: the design's Look table and the approved
//! mockup page's tokens for the strip, the menu and the cards.
//!
//! The dark and light schemes use the palette's hues, one step deeper in
//! light. Each board takes two neighboring hues of the palette, and its
//! hidden tiles blend from one to the other across the board in Oklab, a
//! perceptual space, so the blend never passes through a muddy middle.
//! Oklab is worked in floating point, which is fine here since it only
//! draws. High contrast uses whole colors only.

use window_frame::Colour;

use crate::Scheme;

/// How many pairs of neighboring hues a board may take.
pub const HUE_PAIRS: usize = 6;

/// Every color a scheme gives the game apart from the hidden tiles'
/// hues, which [`tile_color`] gives.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The scheme these are for.
    pub scheme: Scheme,
    /// The floor of an open tile.
    pub floor: Colour,
    /// The lines between open tiles.
    pub grid: Colour,
    /// The floor of the mine that was hit.
    pub hit: Colour,
    /// The ring round the tile the keyboard is on.
    pub cursor: Colour,
    /// The numbers 1 to 8, at places 1 to 8; place 0 is unused.
    pub numbers: [Colour; 9],
    /// The flag's pole and its outline.
    pub pole: Colour,
    /// The flag's cloth.
    pub cloth: Colour,
    /// The cross over a wrong flag.
    pub cross: Colour,
    /// A mine's body.
    pub mine: Colour,
    /// The glint on a mine's body, if it has one.
    pub glint: Option<Colour>,
    /// The light in a mine's heart.
    pub heart: Colour,
    /// The window's own ground, around the board and under the menu.
    pub ground: Colour,
    /// The status strip's ground and the menu's panel.
    pub pane: Colour,
    /// Lines between parts.
    pub border: Colour,
    /// The edge of a control.
    pub control: Colour,
    /// Words.
    pub text: Colour,
    /// Quiet words.
    pub muted: Colour,
    /// The color of what is chosen.
    pub accent: Colour,
    /// The card's title.
    pub title: Colour,
    /// The ring round the row that has the keyboard.
    pub focus: Colour,
    /// The badge for a new best, and its ground.
    pub badge: Colour,
    /// What lies behind a card, laid over the board.
    pub scrim: Colour,
    /// A button's colors from top to bottom.
    pub button: [Colour; 4],
    /// A button's edge.
    pub button_edge: Colour,
    /// The default button's colors from top to bottom.
    pub primary: [Colour; 4],
    /// The default button's edge.
    pub primary_edge: Colour,
    /// The default button's words.
    pub primary_text: Colour,
    /// The color of the band of light that crosses a won board.
    pub band: Colour,
}

const fn rgb(value: u32) -> Colour {
    Colour::rgb(value)
}

/// The colors of `scheme`.
#[must_use]
pub fn look(scheme: Scheme) -> Look {
    match scheme {
        Scheme::Dark => Look {
            scheme,
            floor: rgb(0x0E_1828),
            grid: rgb(0x1D_2C42),
            hit: rgb(0x8A_2E26),
            cursor: rgb(0x8F_D0FF),
            numbers: [
                rgb(0),
                rgb(0x8F_B8FF),
                rgb(0x5F_C9B8),
                rgb(0xF0_C26E),
                rgb(0xF0_8A7A),
                rgb(0xB7_9BF2),
                rgb(0xA8_D672),
                rgb(0xF2_9BC4),
                rgb(0xC9_D6E6),
            ],
            pole: rgb(0x14_233A),
            cloth: rgb(0xF4_F7FB),
            cross: rgb(0xFF_9C92),
            mine: rgb(0xD7_E2F0),
            glint: Some(rgb(0xFF_FFFF)),
            heart: rgb(0xF0_8A7A),
            ground: rgb(0x10_1A28),
            pane: rgb(0x15_2238),
            border: rgb(0x26_3852),
            control: rgb(0x6F_88A8),
            text: rgb(0xE8_F0FA),
            muted: rgb(0xA2_B5CC),
            accent: rgb(0x6C_B2FF),
            title: rgb(0x9C_D0FF),
            focus: rgb(0x8F_D0FF),
            badge: rgb(0x7F_D69A),
            scrim: rgb(0x04_0A14).covering(140),
            button: [rgb(0x3A_5677), rgb(0x24_405F), rgb(0x17_2E4A), rgb(0x1E_3A5B)],
            button_edge: rgb(0x48_709E),
            primary: [rgb(0x3F_6DA0), rgb(0x2F_5F94), rgb(0x1F_4C80), rgb(0x2A_5C96)],
            primary_edge: rgb(0x7D_BBFF),
            primary_text: rgb(0xE8_F0FA),
            band: rgb(0xFF_FFFF),
        },
        Scheme::Light => Look {
            scheme,
            floor: rgb(0xF3_F6FA),
            grid: rgb(0xD9_E1EB),
            hit: rgb(0xF3_B1A8),
            cursor: rgb(0x1C_62B0),
            numbers: [
                rgb(0),
                rgb(0x1C_62B0),
                rgb(0x1F_7A6C),
                rgb(0x9A_6408),
                rgb(0xB0_281F),
                rgb(0x6B_47B8),
                rgb(0x4E_7D1E),
                rgb(0xA3_336B),
                rgb(0x4E_5966),
            ],
            pole: rgb(0x14_233A),
            cloth: rgb(0xF4_F7FB),
            cross: rgb(0xB0_281F),
            mine: rgb(0x14_233A),
            glint: Some(rgb(0x5C_7392)),
            heart: rgb(0xD9_604E),
            ground: rgb(0xFF_FFFF),
            pane: rgb(0xF5_F8FC),
            border: rgb(0xD4_DDE7),
            control: rgb(0x6B_7989),
            text: rgb(0x1B_1F24),
            muted: rgb(0x4E_5966),
            accent: rgb(0x1C_62B0),
            title: rgb(0x17_3E7A),
            focus: rgb(0x1C_62B0),
            badge: rgb(0x1D_6A31),
            scrim: rgb(0xEC_F1F6).covering(107),
            button: [rgb(0xFD_FEFF), rgb(0xEE_F1F5), rgb(0xDF_E4EB), rgb(0xE9_EDF2)],
            button_edge: rgb(0x89_96A5),
            primary: [rgb(0xF3_FAFF), rgb(0xDC_EFFC), rgb(0xC2_E4FB), rgb(0xAD_D9F6)],
            primary_edge: rgb(0x3D_7DB5),
            primary_text: rgb(0x1B_1F24),
            band: rgb(0xFF_FFFF),
        },
        Scheme::HighContrast => Look {
            scheme,
            floor: rgb(0),
            grid: rgb(0xFF_FFFF),
            hit: rgb(0xFF_8C8C),
            cursor: rgb(0x00_E5FF),
            numbers: [
                rgb(0),
                rgb(0x6F_E7FF),
                rgb(0x7C_FF9B),
                rgb(0xFF_D166),
                rgb(0xFF_8C8C),
                rgb(0xFF_FFFF),
                rgb(0xFF_FFFF),
                rgb(0xFF_FFFF),
                rgb(0xFF_FFFF),
            ],
            pole: rgb(0),
            cloth: rgb(0),
            cross: rgb(0xFF_8C8C),
            mine: rgb(0xFF_FFFF),
            glint: None,
            heart: rgb(0),
            ground: rgb(0),
            pane: rgb(0),
            border: rgb(0xFF_FFFF),
            control: rgb(0xFF_FFFF),
            text: rgb(0xFF_FFFF),
            muted: rgb(0xFF_FFFF),
            accent: rgb(0xFF_D166),
            title: rgb(0xFF_FFFF),
            focus: rgb(0x00_E5FF),
            badge: rgb(0x7C_FF9B),
            scrim: rgb(0).covering(0),
            button: [rgb(0); 4],
            button_edge: rgb(0xFF_FFFF),
            primary: [rgb(0x1A_1400); 4],
            primary_edge: rgb(0xFF_D166),
            primary_text: rgb(0xFF_D166),
            band: rgb(0xFF_FFFF),
        },
    }
}

/// The yellow of a hidden tile in high contrast.
pub const HIDDEN_HIGH_CONTRAST: Colour = rgb(0xFF_D166);

/// The six hues, in the order that makes each neighbor of the next.
const HUES: [(u32, u32); 6] = [
    // Sky.
    (0x8F_B8FF, 0x4A_7FD6),
    // Violet.
    (0xB7_9BF2, 0x8A_63D2),
    // Coral.
    (0xF0_8A7A, 0xD9_604E),
    // Amber.
    (0xF0_C26E, 0xD9_952B),
    // Lime.
    (0xA8_D672, 0x6F_A83A),
    // Teal.
    (0x5F_C9B8, 0x2E_9C8B),
];

/// The pair of neighboring hues numbered `pair` (0 to [`HUE_PAIRS`] - 1) in
/// `scheme`: sky and violet, violet and coral, coral and amber, amber
/// and lime, lime and teal, teal and sky.
#[must_use]
pub fn hue_pair(scheme: Scheme, pair: usize) -> (Colour, Colour) {
    let pick = |index: usize| {
        let (dark, light) = HUES[index % HUES.len()];
        rgb(if scheme == Scheme::Light { light } else { dark })
    };
    (pick(pair), pick(pair + 1))
}

/// A color in Oklab, as lightness, green-red and blue-yellow.
type Lab = [f32; 3];

fn to_linear(part: u8) -> f32 {
    let value = f32::from(part) / 255.0;
    if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded =
        if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0).round() as u8
}

fn to_lab(color: Colour) -> Lab {
    let (r, g, b) = (to_linear(color.red), to_linear(color.green), to_linear(color.blue));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_lab([lightness, a, b]: Lab) -> Colour {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Colour {
        red: from_linear(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        green: from_linear(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        blue: from_linear(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        cover: 255,
    }
}

/// `from` and `to` blended `share` of the way, from 0 to 1, in Oklab.
#[must_use]
pub fn blend(from: Colour, to: Colour, share: f32) -> Colour {
    let (a, b) = (to_lab(from), to_lab(to));
    let share = share.clamp(0.0, 1.0);
    from_lab([0, 1, 2].map(|part| a[part] + (b[part] - a[part]) * share))
}

/// `from` with `share` of 1 of `to` mixed in, as a web page's gradient
/// mixes its tile highlights.
#[must_use]
pub fn mix(from: Colour, to: Colour, share: f32) -> Colour {
    from.towards(to, (share.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The base color of the hidden tile at (`x`, `y`) of a board of
/// `columns` by `rows` whose hues are `hues`: the first at the top left
/// blending into the second at the bottom right, mostly across.
#[must_use]
pub fn tile_color(
    hues: (Colour, Colour),
    (x, y): (usize, usize),
    (columns, rows): (usize, usize),
) -> Colour {
    let across = x as f32 / (columns - 1).max(1) as f32;
    let down = y as f32 / (rows - 1).max(1) as f32;
    blend(hues.0, hues.1, across * 0.75 + down * 0.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dark_scheme_has_the_designs_floor_numbers_and_cursor() {
        let look = look(Scheme::Dark);
        assert_eq!(look.floor, Colour::rgb(0x0E1828));
        assert_eq!(look.grid, Colour::rgb(0x1D2C42));
        assert_eq!(look.hit, Colour::rgb(0x8A2E26));
        assert_eq!(look.cursor, Colour::rgb(0x8FD0FF));
        assert_eq!(look.numbers[1], Colour::rgb(0x8FB8FF));
        assert_eq!(look.numbers[8], Colour::rgb(0xC9D6E6));
    }

    #[test]
    fn the_light_scheme_has_the_designs_deeper_colors() {
        let look = look(Scheme::Light);
        assert_eq!(look.floor, Colour::rgb(0xF3F6FA));
        assert_eq!(look.numbers[1], Colour::rgb(0x1C62B0));
        assert_eq!(look.numbers[8], Colour::rgb(0x4E5966));
        assert_eq!(look.hit, Colour::rgb(0xF3B1A8));
        assert_eq!(look.cursor, Colour::rgb(0x1C62B0));
    }

    #[test]
    fn high_contrast_uses_whole_colors_and_nothing_see_through() {
        let look = look(Scheme::HighContrast);
        assert_eq!(look.floor, Colour::BLACK);
        assert_eq!(look.grid, Colour::WHITE);
        assert_eq!(look.cursor, Colour::rgb(0x00E5FF));
        assert_eq!(look.scrim.cover, 0);
        assert!(look.glint.is_none());
        for color in look.numbers[1..].iter().chain([&look.text, &look.border, &look.accent]) {
            assert_eq!(color.cover, 255);
        }
    }

    #[test]
    fn the_hue_pairs_are_neighbors_around_the_palette() {
        let (sky, violet) = hue_pair(Scheme::Dark, 0);
        assert_eq!(sky, Colour::rgb(0x8FB8FF));
        assert_eq!(violet, Colour::rgb(0xB79BF2));
        let (teal, sky_again) = hue_pair(Scheme::Dark, HUE_PAIRS - 1);
        assert_eq!(teal, Colour::rgb(0x5FC9B8));
        assert_eq!(sky_again, sky);
        assert_eq!(hue_pair(Scheme::Light, 2).0, Colour::rgb(0xD9604E));
    }

    #[test]
    fn the_blend_starts_at_one_hue_and_ends_at_the_other() {
        let hues = hue_pair(Scheme::Dark, 0);
        assert_eq!(tile_color(hues, (0, 0), (16, 16)), hues.0);
        assert_eq!(tile_color(hues, (15, 15), (16, 16)), hues.1);
        let middle = tile_color(hues, (8, 8), (16, 16));
        assert_ne!(middle, hues.0);
        assert_ne!(middle, hues.1);
    }

    #[test]
    fn oklab_keeps_a_blend_as_bright_as_its_ends() {
        // Mixing sRGB values of two bright hues would sag in the middle;
        // Oklab keeps the lightness between the ends'.
        let (a, b) = hue_pair(Scheme::Dark, 3);
        let middle = blend(a, b, 0.5);
        let light = |color: Colour| to_lab(color)[0];
        let (low, high) = (light(a).min(light(b)), light(a).max(light(b)));
        assert!(light(middle) >= low - 0.02 && light(middle) <= high + 0.02);
    }
}
