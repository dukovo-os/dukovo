// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Suits, ranks, cards, the decks of the four games and the shuffle.
//!
//! A deal is a seed and a game, so [`shuffle`] must give the same order
//! for a seed on every machine: it is Fisher-Yates over `game-kit`'s
//! seeded generator, whose output the crate pins. Spider plays with 104
//! cards, so a card also says which copy of itself it is; two cards are the
//! same card only when suit, rank and copy all agree.

use std::num::NonZeroU32;

use game_kit::random::Random;
use serde::{Deserialize, Serialize};

/// The two colors of the traditional deck.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Color {
    /// Spades and clubs.
    Black,
    /// Hearts and diamonds.
    Red,
}

/// One of the four suits, in the order of the foundations.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Suit {
    /// Black.
    Spades,
    /// Red.
    Hearts,
    /// Red.
    Diamonds,
    /// Black.
    Clubs,
}

impl Suit {
    /// The four suits, spades first.
    pub const ALL: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];

    /// The place of the suit in [`Suit::ALL`], which is also the number of
    /// its foundation.
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }

    /// The suit's color.
    #[must_use]
    pub fn color(self) -> Color {
        match self {
            Suit::Spades | Suit::Clubs => Color::Black,
            Suit::Hearts | Suit::Diamonds => Color::Red,
        }
    }
}

/// A rank from ace (1) to king (13).
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[repr(u8)]
pub enum Rank {
    /// 1.
    Ace = 1,
    /// 2.
    Two,
    /// 3.
    Three,
    /// 4.
    Four,
    /// 5.
    Five,
    /// 6.
    Six,
    /// 7.
    Seven,
    /// 8.
    Eight,
    /// 9.
    Nine,
    /// 10.
    Ten,
    /// 11.
    Jack,
    /// 12.
    Queen,
    /// 13.
    King,
}

impl Rank {
    /// The thirteen ranks, ace first.
    pub const ALL: [Rank; 13] = [
        Rank::Ace,
        Rank::Two,
        Rank::Three,
        Rank::Four,
        Rank::Five,
        Rank::Six,
        Rank::Seven,
        Rank::Eight,
        Rank::Nine,
        Rank::Ten,
        Rank::Jack,
        Rank::Queen,
        Rank::King,
    ];

    /// The rank's number, 1 for the ace up to 13 for the king.
    #[must_use]
    pub fn number(self) -> u8 {
        self as u8
    }

    /// The rank with `number`, or `None` outside 1 to 13.
    #[must_use]
    pub fn from_number(number: u8) -> Option<Rank> {
        Rank::ALL.get(usize::from(number).checked_sub(1)?).copied()
    }
}

/// A playing card.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Card {
    /// The suit.
    pub suit: Suit,
    /// The rank.
    pub rank: Rank,
    /// Which copy of the suit and rank this is: always 0 in a 52-card
    /// deck, 0 to 7 in a Spider deck of one suit.
    pub copy: u8,
}

impl Card {
    /// A card of `suit` and `rank`, the copy `copy`.
    #[must_use]
    pub fn new(suit: Suit, rank: Rank, copy: u8) -> Card {
        Card { suit, rank, copy }
    }

    /// The color of the card's suit.
    #[must_use]
    pub fn color(self) -> Color {
        self.suit.color()
    }

    /// Whether this card may be laid on `below` in a column that builds
    /// down in alternating colors: one rank lower, the other color.
    #[must_use]
    pub fn fits_on(self, below: Card) -> bool {
        self.rank.number() + 1 == below.rank.number() && self.color() != below.color()
    }
}

/// How many suits a Spider deck holds.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum SuitCount {
    /// Spades only, eight copies.
    One,
    /// Spades and hearts, four copies of each.
    Two,
    /// All four suits, two copies of each.
    Four,
}

impl SuitCount {
    /// The number of suits.
    #[must_use]
    pub fn suits(self) -> usize {
        match self {
            SuitCount::One => 1,
            SuitCount::Two => 2,
            SuitCount::Four => 4,
        }
    }
}

/// The 52 cards of one deck, in suit and rank order.
#[must_use]
pub fn standard_deck() -> Vec<Card> {
    Suit::ALL.iter().flat_map(|&suit| Rank::ALL.map(|rank| Card::new(suit, rank, 0))).collect()
}

/// The 104 cards of a Spider deck of `suits`, in suit, copy and rank order.
#[must_use]
pub fn spider_deck(suits: SuitCount) -> Vec<Card> {
    let kinds = suits.suits();
    let copies = 8 / kinds;
    let mut cards = Vec::with_capacity(104);
    for &suit in &Suit::ALL[..kinds] {
        for copy in 0..copies {
            let copy = u8::try_from(copy).unwrap_or(u8::MAX);
            cards.extend(Rank::ALL.map(|rank| Card::new(suit, rank, copy)));
        }
    }
    cards
}

/// Puts `cards` in the order `seed` always gives them.
pub fn shuffle(cards: &mut [Card], seed: u64) {
    let mut random = Random::seeded(seed);
    for end in (1..cards.len()).rev() {
        // A deck has at most 104 cards, so `end` fits in 32 bits.
        let bound = NonZeroU32::MIN.saturating_add(end as u32);
        cards.swap(end, random.below(bound) as usize);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn a_standard_deck_holds_each_card_once() {
        let deck = standard_deck();
        assert_eq!(deck.len(), 52);
        assert_eq!(deck.iter().collect::<HashSet<_>>().len(), 52);
    }

    #[test]
    fn spider_decks_hold_104_distinct_cards_of_the_chosen_suits() {
        for (suits, kinds) in [(SuitCount::One, 1), (SuitCount::Two, 2), (SuitCount::Four, 4)] {
            let deck = spider_deck(suits);
            assert_eq!(deck.len(), 104);
            assert_eq!(deck.iter().collect::<HashSet<_>>().len(), 104);
            assert_eq!(deck.iter().map(|card| card.suit).collect::<HashSet<_>>().len(), kinds);
        }
    }

    #[test]
    fn suits_have_their_colors_and_places() {
        assert_eq!(Suit::Spades.color(), Color::Black);
        assert_eq!(Suit::Hearts.color(), Color::Red);
        assert_eq!(Suit::Diamonds.color(), Color::Red);
        assert_eq!(Suit::Clubs.color(), Color::Black);
        assert_eq!(Suit::Diamonds.index(), 2);
    }

    #[test]
    fn ranks_convert_to_numbers_and_back() {
        for number in 1..=13 {
            assert_eq!(Rank::from_number(number).map(Rank::number), Some(number));
        }
        assert_eq!(Rank::from_number(0), None);
        assert_eq!(Rank::from_number(14), None);
    }

    #[test]
    fn a_card_fits_on_the_next_rank_up_of_the_other_color() {
        let six = Card::new(Suit::Hearts, Rank::Six, 0);
        assert!(six.fits_on(Card::new(Suit::Clubs, Rank::Seven, 0)));
        assert!(six.fits_on(Card::new(Suit::Spades, Rank::Seven, 0)));
        assert!(!six.fits_on(Card::new(Suit::Diamonds, Rank::Seven, 0)));
        assert!(!six.fits_on(Card::new(Suit::Clubs, Rank::Eight, 0)));
        assert!(!six.fits_on(Card::new(Suit::Clubs, Rank::Six, 0)));
    }

    #[test]
    fn a_seed_gives_one_order_and_keeps_every_card() {
        let mut first = spider_deck(SuitCount::Four);
        let mut second = first.clone();
        shuffle(&mut first, 99);
        shuffle(&mut second, 99);
        assert_eq!(first, second);
        assert_ne!(first, spider_deck(SuitCount::Four));
        let mut sorted: Vec<_> =
            first.iter().map(|card| (card.suit, card.rank, card.copy)).collect();
        sorted.sort();
        let mut original: Vec<_> = spider_deck(SuitCount::Four)
            .iter()
            .map(|card| (card.suit, card.rank, card.copy))
            .collect();
        original.sort();
        assert_eq!(sorted, original);
    }

    #[test]
    fn different_seeds_give_different_orders() {
        let mut first = standard_deck();
        let mut second = standard_deck();
        shuffle(&mut first, 1);
        shuffle(&mut second, 2);
        assert_ne!(first, second);
    }
}
