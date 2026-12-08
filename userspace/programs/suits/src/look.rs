// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of each scheme: the design's Look table and the approved
//! mockup page's tokens for the table, the cards, the strip and the menu.
//!
//! The dark and light schemes use the desktop palette's hues, one step
//! deeper in light. High contrast uses whole colors only: black, white,
//! yellow for what the cursor marks, and the deeper reds, blues and greens
//! that keep a suit readable on a white card.

use serde::{Deserialize, Serialize};
use window_frame::Colour;

use crate::Scheme;
use crate::cards::Suit;

/// The pattern on the back of a card.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Back {
    /// Blue.
    Tide,
    /// Coral and amber.
    Ember,
    /// Gray and violet.
    Slate,
}

impl Back {
    /// The three backs, in the order the menu shows them.
    pub const ALL: [Back; 3] = [Back::Tide, Back::Ember, Back::Slate];

    /// The back's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Back::Tide => "Tide",
            Back::Ember => "Ember",
            Back::Slate => "Slate",
        }
    }
}

/// The colors of a card's back.
#[derive(Clone, Copy, Debug)]
pub struct BackLook {
    /// The color at the top left.
    pub from: Colour,
    /// The color at the bottom right.
    pub to: Colour,
    /// The pattern's color.
    pub mark: Colour,
    /// The card's edge.
    pub edge: Colour,
}

const fn rgb(value: u32) -> Colour {
    Colour::rgb(value)
}

/// The colors of `back` in `scheme`. High contrast has one back for all:
/// black with a white cross-hatch.
#[must_use]
pub fn back_look(scheme: Scheme, back: Back) -> BackLook {
    if scheme == Scheme::HighContrast {
        return BackLook { from: rgb(0), to: rgb(0), mark: rgb(0xFF_FFFF), edge: rgb(0xFF_FFFF) };
    }
    let (from, to, mark, edge) = match back {
        Back::Tide => (0x2F_5F94, 0x17_3E7A, 0x8F_D0FF, 0x0E_2A4F),
        Back::Ember => (0xF0_8A7A, 0xE0_A14A, 0xFF_F4E0, 0x7A_3A22),
        Back::Slate => (0x6B_7A90, 0x6A_5A96, 0xE6_E0FF, 0x2C_2A44),
    };
    BackLook { from: rgb(from), to: rgb(to), mark: rgb(mark), edge: rgb(edge) }
}

/// Every color a scheme gives the game.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The scheme these are for.
    pub scheme: Scheme,
    /// The table's color in the middle.
    pub table_middle: Colour,
    /// The table's color at its edges.
    pub table_edge: Colour,
    /// The line round an empty place.
    pub place: Colour,
    /// The letter inside an empty place.
    pub place_mark: Colour,
    /// What an empty place is filled with: a shade over the table.
    pub place_fill: Colour,
    /// A card's face.
    pub face: Colour,
    /// A card's edge.
    pub edge: Colour,
    /// What lies under a card, which a card's shadow is made of.
    pub shadow: Option<Colour>,
    /// The ring round the card the cursor is on, and a hint.
    pub ring: Colour,
    /// The outline of a pile that takes the cards held.
    pub target: Colour,
    /// The words on the table.
    pub word: Colour,
    /// The window's own ground, under the menu.
    pub ground: Colour,
    /// The status strip's ground and a menu panel's.
    pub pane: Colour,
    /// Lines between parts.
    pub border: Colour,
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
    /// The badge for a new best.
    pub badge: Colour,
    /// What lies behind a card, laid over the table.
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
    /// The black suits and the red ones.
    pub black: Colour,
    /// The red suits.
    pub red: Colour,
}

/// The colors of `scheme`.
#[must_use]
pub fn look(scheme: Scheme) -> Look {
    match scheme {
        Scheme::Dark => Look {
            scheme,
            table_middle: rgb(0x16_263B),
            table_edge: rgb(0x0F_1A2A),
            place: rgb(0x2A_3B52),
            place_mark: rgb(0x22_344B),
            place_fill: rgb(0).covering(31),
            face: rgb(0xF7_F4EE),
            edge: rgb(0xC9_CED6),
            shadow: Some(rgb(0).covering(115)),
            ring: rgb(0x8F_D0FF),
            target: rgb(0x8F_D0FF),
            word: rgb(0xA2_B5CC),
            ground: rgb(0x10_1A28),
            pane: rgb(0x15_2238),
            border: rgb(0x26_3852),
            text: rgb(0xE8_F0FA),
            muted: rgb(0xA2_B5CC),
            accent: rgb(0x6C_B2FF),
            on_accent: rgb(0x06_121F),
            title: rgb(0x9C_D0FF),
            badge: rgb(0x7F_D69A),
            scrim: rgb(0x04_0A14).covering(140),
            button: [rgb(0x3A_5677), rgb(0x24_405F), rgb(0x17_2E4A), rgb(0x1E_3A5B)],
            button_edge: rgb(0x48_709E),
            primary: [rgb(0x3F_6DA0), rgb(0x2F_5F94), rgb(0x1F_4C80), rgb(0x2A_5C96)],
            primary_edge: rgb(0x7D_BBFF),
            primary_text: rgb(0xE8_F0FA),
            black: rgb(0x1B_1F24),
            red: rgb(0xC8_323C),
        },
        Scheme::Light => Look {
            scheme,
            table_middle: rgb(0xE9_EEF4),
            table_edge: rgb(0xDC_E4EE),
            place: rgb(0xB8_C2CF),
            place_mark: rgb(0xC9_D2DD),
            place_fill: rgb(0).covering(8),
            face: rgb(0xFF_FFFF),
            edge: rgb(0xB8_C2CF),
            shadow: Some(rgb(0x14_2846).covering(56)),
            ring: rgb(0x2F_5F94),
            target: rgb(0x2F_5F94),
            word: rgb(0x4E_5966),
            ground: rgb(0xFF_FFFF),
            pane: rgb(0xF5_F8FC),
            border: rgb(0xD4_DDE7),
            text: rgb(0x1B_1F24),
            muted: rgb(0x4E_5966),
            accent: rgb(0x1C_62B0),
            on_accent: rgb(0xFF_FFFF),
            title: rgb(0x17_3E7A),
            badge: rgb(0x1D_6A31),
            scrim: rgb(0xEC_F1F6).covering(107),
            button: [rgb(0xFD_FEFF), rgb(0xEE_F1F5), rgb(0xDF_E4EB), rgb(0xE9_EDF2)],
            button_edge: rgb(0x89_96A5),
            primary: [rgb(0xF3_FAFF), rgb(0xDC_EFFC), rgb(0xC2_E4FB), rgb(0xAD_D9F6)],
            primary_edge: rgb(0x3D_7DB5),
            primary_text: rgb(0x1B_1F24),
            black: rgb(0x1B_1F24),
            red: rgb(0xC8_323C),
        },
        Scheme::HighContrast => Look {
            scheme,
            table_middle: rgb(0),
            table_edge: rgb(0),
            place: rgb(0xFF_FFFF),
            place_mark: rgb(0xFF_FFFF),
            place_fill: rgb(0).covering(0),
            face: rgb(0xFF_FFFF),
            edge: rgb(0),
            shadow: None,
            ring: rgb(0xFF_D166),
            target: rgb(0xFF_D166),
            word: rgb(0xFF_FFFF),
            ground: rgb(0),
            pane: rgb(0),
            border: rgb(0xFF_FFFF),
            text: rgb(0xFF_FFFF),
            muted: rgb(0xFF_FFFF),
            accent: rgb(0xFF_D166),
            on_accent: rgb(0),
            title: rgb(0xFF_FFFF),
            badge: rgb(0x7C_FF9B),
            scrim: rgb(0).covering(0),
            button: [rgb(0); 4],
            button_edge: rgb(0xFF_FFFF),
            primary: [rgb(0x1A_1400); 4],
            primary_edge: rgb(0xFF_D166),
            primary_text: rgb(0xFF_D166),
            black: rgb(0),
            red: rgb(0xB0_0020),
        },
    }
}

impl Look {
    /// The color of `suit`: two colors, or four when `four` says so.
    #[must_use]
    pub fn suit(&self, suit: Suit, four: bool) -> Colour {
        let high = self.scheme == Scheme::HighContrast;
        match (suit, four) {
            (Suit::Spades, _) => self.black,
            (Suit::Hearts, _) => self.red,
            (Suit::Diamonds, false) => self.red,
            (Suit::Diamonds, true) => rgb(if high { 0x00_39A6 } else { 0x2F_6FD0 }),
            (Suit::Clubs, false) => self.black,
            (Suit::Clubs, true) => rgb(if high { 0x00_6B2E } else { 0x2E_8B57 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_contrast_uses_only_whole_colors() {
        let look = look(Scheme::HighContrast);
        for colour in [
            look.table_middle,
            look.place,
            look.face,
            look.edge,
            look.ring,
            look.target,
            look.text,
            look.red,
            look.black,
            look.suit(Suit::Diamonds, true),
            look.suit(Suit::Clubs, true),
        ] {
            assert_eq!(colour.cover, 255);
        }
        assert!(look.shadow.is_none());
    }

    #[test]
    fn the_four_color_deck_gives_each_suit_its_own_color() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let look = look(scheme);
            let colors: Vec<_> = Suit::ALL
                .iter()
                .map(|&suit| look.suit(suit, true))
                .map(|c| (c.red, c.green, c.blue))
                .collect();
            for (index, one) in colors.iter().enumerate() {
                assert!(!colors[index + 1..].contains(one), "{scheme:?}");
            }
        }
    }

    #[test]
    fn the_two_color_deck_has_black_spades_and_clubs_and_red_hearts_and_diamonds() {
        let look = look(Scheme::Dark);
        assert_eq!(look.suit(Suit::Clubs, false), look.suit(Suit::Spades, false));
        assert_eq!(look.suit(Suit::Diamonds, false), look.suit(Suit::Hearts, false));
        assert_ne!(look.suit(Suit::Clubs, false), look.suit(Suit::Hearts, false));
    }

    #[test]
    fn the_three_backs_differ_and_high_contrast_has_one() {
        let a = back_look(Scheme::Dark, Back::Tide);
        let b = back_look(Scheme::Dark, Back::Ember);
        assert_ne!((a.from.red, a.from.blue), (b.from.red, b.from.blue));
        let x = back_look(Scheme::HighContrast, Back::Tide);
        let y = back_look(Scheme::HighContrast, Back::Slate);
        assert_eq!((x.from, x.mark), (y.from, y.mark));
    }
}
