// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What happens in a move, and why one is refused.

use super::{Card, Pile, Suit};

/// What happened in a move, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Cards went from a pile to another; `card` is the one now on top.
    /// A card that went face down has no name.
    Moved {
        /// Where from.
        from: Pile,
        /// Where to.
        to: Pile,
        /// How many.
        count: u8,
        /// The top card, when it can be seen.
        card: Option<Card>,
    },
    /// A card came to lie uncovered and was turned.
    Turned {
        /// Where it lies.
        pile: Pile,
        /// The card.
        card: Card,
    },
    /// The turned cards became the stock again.
    Redealt,
    /// A run from king to ace went to a foundation.
    Run {
        /// Its suit.
        suit: Suit,
        /// The column it left.
        from: Pile,
        /// The foundation it lies on.
        to: Pile,
    },
    /// A peak of TriPeaks is cleared.
    Peak(u8),
    /// A row of the pyramid is cleared, from 0 at the top.
    Row(u8),
    /// The game is won.
    Won,
}

/// The events of one move.
pub type Events = Vec<Event>;

/// Why a move is not allowed now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The solitaire has no such move.
    NoSuchMove,
    /// The game is won, and nothing moves.
    Over,
    /// There are not that many cards there.
    Empty,
    /// A card among them lies face down.
    FaceDown,
    /// Only a run moves together: in turn red and black, or of one suit.
    NotARun,
    /// A column takes a card one below its own, of the other color.
    WrongColor,
    /// The card does not fit the one it would lie on.
    WrongRank,
    /// Only a king goes to an empty column.
    OnlyKing,
    /// A foundation takes its suit from the ace up.
    NotNextUp,
    /// The free cell holds a card.
    CellTaken,
    /// The free cells and empty columns carry no more than this many.
    TooMany {
        /// The most that can go there now.
        room: u8,
    },
    /// Every column needs a card before the next row is dealt.
    EmptyColumn,
    /// The stock is empty.
    StockEmpty,
    /// Another card lies on it.
    Covered,
    /// The card is not one above or below the turned card.
    NotAdjacent,
    /// The two do not make 13.
    NotThirteen,
    /// The game holds no more moves.
    TooLong,
}
