// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of each scheme, from the design's table and the approved
//! mockup page: the window's tokens (grounds, words, controls) and the
//! board's parts (floor, walls, snake, berry).
//!
//! High contrast takes whole colors only: none of its colors covers less
//! than all of a pixel, and the drawing never blends two of them.

use game_kit::window::Scheme;
use window_frame::Colour;

/// Every color the window uses in one scheme.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Whether the scheme takes whole colors only, and so no soft edges.
    pub whole_colors_only: bool,
    /// The window's ground.
    pub ground: Colour,
    /// The status strip's and the menu box's ground.
    pub pane: Colour,
    /// The ground of a control's well.
    pub sunken: Colour,
    /// The thin lines between parts.
    pub border: Colour,
    /// The outline of radio buttons and of the segments.
    pub control: Colour,
    /// The words that matter.
    pub text: Colour,
    /// The labels.
    pub muted: Colour,
    /// The chosen segment and the radio buttons' dots.
    pub accent: Colour,
    /// The words on the accent.
    pub on_accent: Colour,
    /// The words of a card's heading.
    pub heading: Colour,
    /// The keyboard focus ring.
    pub focus: Colour,
    /// The "New best" badge's words and outline.
    pub ok: Colour,
    /// The badge's ground.
    pub ok_soft: Colour,
    /// A button's four gradient stops, top to bottom.
    pub button: [Colour; 4],
    /// A button's outline.
    pub button_outline: Colour,
    /// The default button's four gradient stops.
    pub default_button: [Colour; 4],
    /// The default button's outline.
    pub default_outline: Colour,
    /// The default button's words.
    pub default_text: Colour,
    /// The light line inside a button's edge, where the scheme has one.
    pub button_sheen: Option<Colour>,
    /// What dims the board under a card, where the scheme dims it.
    pub scrim: Option<Colour>,
    /// A card's shadow, where the scheme has one.
    pub card_shadow: Option<Colour>,
    /// The board's floor.
    pub floor: Colour,
    /// The floor's alternate cells, where it has them.
    pub check: Option<Colour>,
    /// The line round the board.
    pub edge: Colour,
    /// The snake's head.
    pub head: Colour,
    /// The snake's tail.
    pub tail: Colour,
    /// The black lines between the snake's cells, where the scheme draws
    /// them.
    pub seams: Option<Colour>,
    /// The snake's eyes.
    pub eye: Colour,
    /// The light spot in each eye, where the scheme has one.
    pub eye_shine: Option<Colour>,
    /// The berry.
    pub berry: Colour,
    /// The berry's light side, where the scheme has one.
    pub berry_shine: Option<Colour>,
    /// The berry's leaf, where the scheme has one.
    pub leaf: Option<Colour>,
    /// The soft glow under the berry, where the scheme has one.
    pub glow: Option<Colour>,
    /// The ring round the berry, where the scheme has one.
    pub ring: Option<Colour>,
    /// A wall's color at its top and at its foot.
    pub wall: [Colour; 2],
    /// The light line on a wall's top edge, where the scheme has one.
    pub wall_light: Option<Colour>,
    /// The line along a wall's lower edge.
    pub wall_line: Colour,
}

const fn rgb(value: u32) -> Colour {
    Colour::rgb(value)
}

impl Look {
    /// The colors of `scheme`.
    #[must_use]
    pub const fn of(scheme: Scheme) -> Look {
        match scheme {
            Scheme::Dark => Look::dark(),
            Scheme::Light => Look::light(),
            Scheme::HighContrast => Look::high_contrast(),
        }
    }

    const fn dark() -> Look {
        Look {
            whole_colors_only: false,
            ground: rgb(0x10_1A28),
            pane: rgb(0x15_2238),
            sunken: rgb(0x0B_131F),
            border: rgb(0x26_3852),
            control: rgb(0x6F_88A8),
            text: rgb(0xE8_F0FA),
            muted: rgb(0xA2_B5CC),
            accent: rgb(0x6C_B2FF),
            on_accent: rgb(0x06_121F),
            heading: rgb(0x9C_D0FF),
            focus: rgb(0x8F_D0FF),
            ok: rgb(0x7F_D69A),
            ok_soft: rgb(0x12_301F),
            button: [rgb(0x3A_5677), rgb(0x24_405F), rgb(0x17_2E4A), rgb(0x1E_3A5B)],
            button_outline: rgb(0x48_709E),
            default_button: [rgb(0x3F_6DA0), rgb(0x2F_5F94), rgb(0x1F_4C80), rgb(0x2A_5C96)],
            default_outline: rgb(0x7D_BBFF),
            default_text: rgb(0xE8_F0FA),
            button_sheen: Some(rgb(0xFF_FFFF).covering(20)),
            scrim: Some(rgb(0x04_0A14).covering(140)),
            card_shadow: Some(rgb(0x00_0000).covering(115)),
            floor: rgb(0x0B_131F),
            check: Some(rgb(0x0E_1828)),
            edge: rgb(0x26_3852),
            head: rgb(0x8F_D0FF),
            tail: rgb(0x2F_5F94),
            seams: None,
            eye: rgb(0x06_121F),
            eye_shine: Some(rgb(0xFF_FFFF).covering(217)),
            berry: rgb(0xF0_C26E),
            berry_shine: Some(rgb(0xFF_E7B0)),
            leaf: Some(rgb(0x7F_D69A)),
            glow: Some(rgb(0xF0_C26E).covering(115)),
            ring: None,
            wall: [rgb(0x3A_5677), rgb(0x1E_3A5B)],
            wall_light: Some(rgb(0x6F_92BA)),
            wall_line: rgb(0x0B_131F),
        }
    }

    const fn light() -> Look {
        Look {
            whole_colors_only: false,
            ground: rgb(0xFF_FFFF),
            pane: rgb(0xF5_F8FC),
            sunken: rgb(0xEC_F1F6),
            border: rgb(0xD4_DDE7),
            control: rgb(0x6B_7989),
            text: rgb(0x1B_1F24),
            muted: rgb(0x4E_5966),
            accent: rgb(0x1C_62B0),
            on_accent: rgb(0xFF_FFFF),
            heading: rgb(0x17_3E7A),
            focus: rgb(0x1C_62B0),
            ok: rgb(0x1D_6A31),
            ok_soft: rgb(0xE2_F3E6),
            button: [rgb(0xFD_FEFF), rgb(0xEE_F1F5), rgb(0xDF_E4EB), rgb(0xE9_EDF2)],
            button_outline: rgb(0x89_96A5),
            default_button: [rgb(0xF3_FAFF), rgb(0xDC_EFFC), rgb(0xC2_E4FB), rgb(0xAD_D9F6)],
            default_outline: rgb(0x3D_7DB5),
            default_text: rgb(0x1B_1F24),
            button_sheen: Some(rgb(0xFF_FFFF).covering(140)),
            scrim: Some(rgb(0xEC_F1F6).covering(107)),
            card_shadow: Some(rgb(0x14_2846).covering(46)),
            floor: rgb(0xEC_F1F6),
            check: Some(rgb(0xE4_EAF1)),
            edge: rgb(0xC3_CEDB),
            head: rgb(0x17_3E7A),
            tail: rgb(0x7F_A7D9),
            seams: None,
            eye: rgb(0xFF_FFFF),
            eye_shine: None,
            berry: rgb(0xD9_822B),
            berry_shine: Some(rgb(0xF6_C188)),
            leaf: Some(rgb(0x1D_6A31)),
            glow: Some(rgb(0xD9_822B).covering(77)),
            ring: None,
            wall: [rgb(0xFD_FEFF), rgb(0xDF_E4EB)],
            wall_light: Some(rgb(0xFF_FFFF)),
            wall_line: rgb(0x89_96A5),
        }
    }

    const fn high_contrast() -> Look {
        const BLACK: Colour = rgb(0x00_0000);
        const WHITE: Colour = rgb(0xFF_FFFF);
        const GOLD: Colour = rgb(0xFF_D166);
        const WARM_BLACK: Colour = rgb(0x1A_1400);
        Look {
            whole_colors_only: true,
            ground: BLACK,
            pane: BLACK,
            sunken: BLACK,
            border: WHITE,
            control: WHITE,
            text: WHITE,
            muted: WHITE,
            accent: GOLD,
            on_accent: BLACK,
            heading: WHITE,
            focus: rgb(0x00_E5FF),
            ok: rgb(0x7C_FF9B),
            ok_soft: BLACK,
            button: [BLACK; 4],
            button_outline: WHITE,
            default_button: [WARM_BLACK; 4],
            default_outline: GOLD,
            default_text: GOLD,
            button_sheen: None,
            scrim: None,
            card_shadow: None,
            floor: BLACK,
            check: None,
            edge: WHITE,
            head: GOLD,
            tail: GOLD,
            seams: Some(BLACK),
            eye: BLACK,
            eye_shine: None,
            berry: rgb(0x7C_FF9B),
            berry_shine: None,
            leaf: None,
            glow: None,
            ring: Some(WHITE),
            wall: [WHITE, WHITE],
            wall_light: None,
            wall_line: BLACK,
        }
    }

    /// Every color of the scheme, for a test that holds a scheme to a
    /// rule about all of them.
    #[cfg(test)]
    pub fn all(&self) -> Vec<Colour> {
        let mut all = vec![
            self.ground,
            self.pane,
            self.sunken,
            self.border,
            self.control,
            self.text,
            self.muted,
            self.accent,
            self.on_accent,
            self.heading,
            self.focus,
            self.ok,
            self.ok_soft,
            self.button_outline,
            self.default_outline,
            self.default_text,
            self.floor,
            self.edge,
            self.head,
            self.tail,
            self.eye,
            self.berry,
            self.wall_line,
        ];
        all.extend(self.button);
        all.extend(self.default_button);
        all.extend(self.wall);
        for optional in [
            self.button_sheen,
            self.scrim,
            self.card_shadow,
            self.check,
            self.seams,
            self.eye_shine,
            self.berry_shine,
            self.leaf,
            self.glow,
            self.ring,
            self.wall_light,
        ] {
            all.extend(optional);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_contrast_takes_whole_colors_only() {
        let look = Look::of(Scheme::HighContrast);
        assert!(look.whole_colors_only);
        assert!(look.all().iter().all(|color| color.cover == 255));
    }

    #[test]
    fn the_design_table_gives_each_scheme_its_snake_and_walls() {
        let dark = Look::of(Scheme::Dark);
        assert_eq!((dark.head, dark.tail), (rgb(0x8F_D0FF), rgb(0x2F_5F94)));
        assert_eq!(dark.wall, [rgb(0x3A_5677), rgb(0x1E_3A5B)]);
        assert_eq!((dark.floor, dark.check), (rgb(0x0B_131F), Some(rgb(0x0E_1828))));
        let light = Look::of(Scheme::Light);
        assert_eq!((light.head, light.tail), (rgb(0x17_3E7A), rgb(0x7F_A7D9)));
        assert_eq!((light.berry, light.leaf), (rgb(0xD9_822B), Some(rgb(0x1D_6A31))));
        let contrast = Look::of(Scheme::HighContrast);
        assert_eq!((contrast.head, contrast.tail), (rgb(0xFF_D166), rgb(0xFF_D166)));
        assert_eq!(contrast.berry, rgb(0x7C_FF9B));
        assert_eq!(contrast.check, None);
    }
}
