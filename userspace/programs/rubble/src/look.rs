// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of each scheme: the design's Look table and the approved
//! mockup page's tokens for the strip, the menu and the cards.
//!
//! The dark and light schemes use the palette's hues, one step deeper in
//! light. High contrast uses only whole colors: black, white and the
//! three bright hues that mark how many hits a brick still takes.

use window_frame::Colour;

use crate::Scheme;
use crate::levels::Hue;
use crate::physics::Power;

/// Every color a scheme gives the game apart from its bricks, capsules
/// and hues, which [`hue`], [`power_color`] and [`hit_color`] give.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The scheme these are for.
    pub scheme: Scheme,
    /// The field's color at its top.
    pub field_top: Colour,
    /// The field's color at its bottom.
    pub field_bottom: Colour,
    /// The faint lines between the field's columns, if it has any.
    pub column_line: Option<Colour>,
    /// The ball's color.
    pub ball: Colour,
    /// The paddle's color at its top.
    pub paddle_top: Colour,
    /// The paddle's color at its bottom.
    pub paddle_bottom: Colour,
    /// The steel brick's base color.
    pub steel: Colour,
    /// The pebble a capsule is, its middle.
    pub pebble: Colour,
    /// The window's own ground, around the field and under the menu.
    pub ground: Colour,
    /// The status strip's ground.
    pub pane: Colour,
    /// The empty bar of a timer.
    pub sunken: Colour,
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
    /// Words on the accent.
    pub on_accent: Colour,
    /// The card's title.
    pub title: Colour,
    /// The ring round the row that has the keyboard.
    pub focus: Colour,
    /// The badge for a new best, and its ground.
    pub badge: Colour,
    /// What lies behind a card, laid over the field.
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
}

const fn rgb(value: u32) -> Colour {
    Colour::rgb(value)
}

/// The colors of `scheme`.
pub fn look(scheme: Scheme) -> Look {
    match scheme {
        Scheme::Dark => Look {
            scheme,
            field_top: rgb(0x0F_1A2A),
            field_bottom: rgb(0x16_263B),
            column_line: Some(rgb(0x8F_D0FF).covering(9)),
            ball: rgb(0xF4_F7FB),
            paddle_top: rgb(0x8F_D0FF),
            paddle_bottom: rgb(0x3D_7CC0),
            steel: rgb(0x86_93A4),
            pebble: rgb(0x1B_2B42),
            ground: rgb(0x10_1A28),
            pane: rgb(0x15_2238),
            sunken: rgb(0x0B_131F),
            border: rgb(0x26_3852),
            control: rgb(0x6F_88A8),
            text: rgb(0xE8_F0FA),
            muted: rgb(0xA2_B5CC),
            accent: rgb(0x6C_B2FF),
            on_accent: rgb(0x06_121F),
            title: rgb(0x9C_D0FF),
            focus: rgb(0x8F_D0FF),
            badge: rgb(0x7F_D69A),
            scrim: rgb(0x04_0A14).covering(140),
            button: [rgb(0x3A_5677), rgb(0x24_405F), rgb(0x17_2E4A), rgb(0x1E_3A5B)],
            button_edge: rgb(0x48_709E),
            primary: [rgb(0x3F_6DA0), rgb(0x2F_5F94), rgb(0x1F_4C80), rgb(0x2A_5C96)],
            primary_edge: rgb(0x7D_BBFF),
            primary_text: rgb(0xE8_F0FA),
        },
        Scheme::Light => Look {
            scheme,
            field_top: rgb(0xF3_F6FA),
            field_bottom: rgb(0xE4_EBF4),
            column_line: Some(rgb(0x17_3E7A).covering(9)),
            ball: rgb(0x14_233A),
            paddle_top: rgb(0x2F_5F94),
            paddle_bottom: rgb(0x17_3E7A),
            steel: rgb(0xA3_ADBA),
            pebble: rgb(0xFF_FFFF),
            ground: rgb(0xFF_FFFF),
            pane: rgb(0xF5_F8FC),
            sunken: rgb(0xEC_F1F6),
            border: rgb(0xD4_DDE7),
            control: rgb(0x6B_7989),
            text: rgb(0x1B_1F24),
            muted: rgb(0x4E_5966),
            accent: rgb(0x1C_62B0),
            on_accent: rgb(0xFF_FFFF),
            title: rgb(0x17_3E7A),
            focus: rgb(0x1C_62B0),
            badge: rgb(0x1D_6A31),
            scrim: rgb(0xEC_F1F6).covering(107),
            button: [rgb(0xFD_FEFF), rgb(0xEE_F1F5), rgb(0xDF_E4EB), rgb(0xE9_EDF2)],
            button_edge: rgb(0x89_96A5),
            primary: [rgb(0xF3_FAFF), rgb(0xDC_EFFC), rgb(0xC2_E4FB), rgb(0xAD_D9F6)],
            primary_edge: rgb(0x3D_7DB5),
            primary_text: rgb(0x1B_1F24),
        },
        Scheme::HighContrast => Look {
            scheme,
            field_top: rgb(0),
            field_bottom: rgb(0),
            column_line: None,
            ball: rgb(0xFF_FFFF),
            paddle_top: rgb(0xFF_D166),
            paddle_bottom: rgb(0xFF_D166),
            steel: rgb(0),
            pebble: rgb(0xFF_FFFF),
            ground: rgb(0),
            pane: rgb(0),
            sunken: rgb(0),
            border: rgb(0xFF_FFFF),
            control: rgb(0xFF_FFFF),
            text: rgb(0xFF_FFFF),
            muted: rgb(0xFF_FFFF),
            accent: rgb(0xFF_D166),
            on_accent: rgb(0),
            title: rgb(0xFF_FFFF),
            focus: rgb(0x00_E5FF),
            badge: rgb(0x7C_FF9B),
            scrim: rgb(0).covering(0),
            button: [rgb(0); 4],
            button_edge: rgb(0xFF_FFFF),
            primary: [rgb(0x1A_1400); 4],
            primary_edge: rgb(0xFF_D166),
            primary_text: rgb(0xFF_D166),
        },
    }
}

/// A level's hue in `scheme`. High contrast has no hues of its own: its
/// bricks take [`hit_color`].
pub fn hue(scheme: Scheme, hue: Hue) -> Colour {
    let (dark, light) = match hue {
        Hue::Coral => (0xF0_8A7A, 0xD9_604E),
        Hue::Amber => (0xF0_C26E, 0xD9_952B),
        Hue::Lime => (0xA8_D672, 0x6F_A83A),
        Hue::Teal => (0x5F_C9B8, 0x2E_9C8B),
        Hue::Sky => (0x8F_B8FF, 0x4A_7FD6),
        Hue::Violet => (0xB7_9BF2, 0x8A_63D2),
    };
    rgb(if scheme == Scheme::Light { light } else { dark })
}

/// The color of a brick in high contrast that takes `left` more hits.
pub fn hit_color(left: u8) -> Colour {
    match left {
        0 | 1 => rgb(0xFF_D166),
        2 => rgb(0x6F_E7FF),
        _ => rgb(0x7C_FF9B),
    }
}

/// The color of a capsule's rim and icon in `scheme`. In high contrast
/// the icon is black on a white pebble.
pub fn power_color(scheme: Scheme, power: Power) -> Colour {
    let (dark, light) = match power {
        Power::Wide => (0x6C_B2FF, 0x1C_62B0),
        Power::Easy => (0x7F_D69A, 0x1D_6A31),
        Power::Triple => (0xB7_9BF2, 0x6B_47B8),
        Power::Catch => (0xF0_C26E, 0x9A_6408),
        Power::Life => (0xFF_9C92, 0xB0_281F),
    };
    match scheme {
        Scheme::Dark => rgb(dark),
        Scheme::Light => rgb(light),
        Scheme::HighContrast => rgb(0),
    }
}

/// `from` with `share` of 1 of `to` mixed in.
pub fn mix(from: Colour, to: Colour, share: f32) -> Colour {
    from.towards(to, (share.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The color of the wall at `column` of a level whose hues are
/// `hues`: the first at the left blending into the second at the right.
pub fn wall_color(scheme: Scheme, hues: (Hue, Hue), column: usize, columns: usize) -> Colour {
    let share = column as f32 / (columns - 1) as f32;
    mix(hue(scheme, hues.0), hue(scheme, hues.1), share)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dark_scheme_has_the_designs_field_ball_and_paddle() {
        let look = look(Scheme::Dark);
        assert_eq!(look.field_top, Colour::rgb(0x0F1A2A));
        assert_eq!(look.field_bottom, Colour::rgb(0x16263B));
        assert_eq!(look.ball, Colour::rgb(0xF4F7FB));
        assert_eq!(
            (look.paddle_top, look.paddle_bottom),
            (Colour::rgb(0x8FD0FF), Colour::rgb(0x3D7CC0))
        );
        assert_eq!(look.steel, Colour::rgb(0x8693A4));
    }

    #[test]
    fn the_light_scheme_has_the_designs_field_ball_and_paddle() {
        let look = look(Scheme::Light);
        assert_eq!(look.field_top, Colour::rgb(0xF3F6FA));
        assert_eq!(look.ball, Colour::rgb(0x14233A));
        assert_eq!(look.paddle_top, Colour::rgb(0x2F5F94));
        assert_eq!(look.steel, Colour::rgb(0xA3ADBA));
    }

    #[test]
    fn high_contrast_uses_whole_colors_and_nothing_see_through() {
        let look = look(Scheme::HighContrast);
        assert_eq!(look.field_top, Colour::BLACK);
        assert_eq!(look.ball, Colour::WHITE);
        assert_eq!(look.paddle_top, Colour::rgb(0xFFD166));
        assert_eq!(look.scrim.cover, 0);
        assert!(look.column_line.is_none());
        for color in [look.text, look.border, look.accent, look.focus, look.primary[0]] {
            assert_eq!(color.cover, 255);
        }
        assert_eq!(hit_color(1), Colour::rgb(0xFFD166));
        assert_eq!(hit_color(2), Colour::rgb(0x6FE7FF));
        assert_eq!(hit_color(3), Colour::rgb(0x7CFF9B));
    }

    #[test]
    fn the_light_hues_are_one_step_deeper_than_the_dark_ones() {
        assert_eq!(hue(Scheme::Dark, Hue::Coral), Colour::rgb(0xF08A7A));
        assert_eq!(hue(Scheme::Light, Hue::Coral), Colour::rgb(0xD9604E));
        assert_eq!(hue(Scheme::Dark, Hue::Violet), Colour::rgb(0xB79BF2));
    }

    #[test]
    fn a_wall_blends_from_its_first_hue_to_its_second() {
        let hues = (Hue::Teal, Hue::Violet);
        assert_eq!(wall_color(Scheme::Dark, hues, 0, 13), hue(Scheme::Dark, Hue::Teal));
        assert_eq!(wall_color(Scheme::Dark, hues, 12, 13), hue(Scheme::Dark, Hue::Violet));
        let middle = wall_color(Scheme::Dark, hues, 6, 13);
        assert_ne!(middle, hue(Scheme::Dark, Hue::Teal));
        assert_ne!(middle, hue(Scheme::Dark, Hue::Violet));
    }

    #[test]
    fn each_capsule_has_its_own_color_in_dark_and_light() {
        for scheme in [Scheme::Dark, Scheme::Light] {
            let colors: std::collections::HashSet<_> = Power::ALL
                .iter()
                .map(|&power| {
                    let c = power_color(scheme, power);
                    (c.red, c.green, c.blue)
                })
                .collect();
            assert_eq!(colors.len(), 5);
        }
        assert_eq!(power_color(Scheme::Dark, Power::Wide), Colour::rgb(0x6CB2FF));
        assert_eq!(power_color(Scheme::Light, Power::Life), Colour::rgb(0xB0281F));
    }
}
