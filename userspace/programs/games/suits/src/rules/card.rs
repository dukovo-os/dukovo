// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cards and the deck.

use dukui::Random;

/// The rank of an ace, the lowest.
pub const ACE: u8 = 1;
/// The rank of a king, the highest.
pub const KING: u8 = 13;
/// The most cards on a table: Spider's two decks.
pub(crate) const MOST_CARDS: usize = 104;

/// A suit, in the order the foundations stand in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Suit {
    /// Black.
    #[default]
    Spades,
    /// Red.
    Hearts,
    /// Red.
    Diamonds,
    /// Black.
    Clubs,
}

/// The four suits.
pub const SUITS: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];

impl Suit {
    /// Whether its cards are red.
    #[must_use]
    pub fn is_red(self) -> bool {
        matches!(self, Suit::Hearts | Suit::Diamonds)
    }
}

/// A card. Spider deals two decks, or one suit several times over, and `copy`
/// keeps two like cards apart, so that each card on a table is one of a kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Card {
    /// The suit.
    pub suit: Suit,
    /// From [`ACE`] to [`KING`].
    pub rank: u8,
    /// Which of the like cards, from 0.
    pub copy: u8,
}

/// `decks` runs from ace to king of each of `suits`, shuffled.
pub(crate) fn shuffled(suits: &[Suit], decks: u8, random: &mut Random) -> Vec<Card> {
    let mut cards = Vec::with_capacity(MOST_CARDS);
    for copy in 0..decks {
        for &suit in suits {
            cards.extend((ACE..=KING).map(|rank| Card { suit, rank, copy }));
        }
    }
    random.shuffle(&mut cards);
    cards
}
