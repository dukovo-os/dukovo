// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places cards lie in, and the moves between them.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::Suit;

const FOUNDATION: u8 = 2;
const CELL: u8 = FOUNDATION + 8;
const COLUMN: u8 = CELL + 4;
/// The number of places on a table.
pub(crate) const PILES: usize = (COLUMN + 28) as usize;

/// A place for cards. A solitaire has the ones it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pile {
    /// The cards not yet dealt, face down.
    Stock,
    /// The cards turned from the stock.
    Waste,
    /// Where cards go to stay: by suit in Klondike and FreeCell, a finished
    /// run each in Spider, and Pyramid's removed cards in number 0.
    Foundation(u8),
    /// A free cell of FreeCell.
    Cell(u8),
    /// A column; in TriPeaks and Pyramid, one place of the peaks or the
    /// pyramid, row by row from the top and left to right.
    Column(u8),
}

impl Pile {
    /// The pile's number among all piles.
    pub(crate) fn index(self) -> usize {
        usize::from(match self {
            Pile::Stock => 0,
            Pile::Waste => 1,
            Pile::Foundation(n) => FOUNDATION + n.min(7),
            Pile::Cell(n) => CELL + n.min(3),
            Pile::Column(n) => COLUMN + n.min(27),
        })
    }

    pub(crate) fn from_index(index: u8) -> Option<Pile> {
        Some(match index {
            0 => Pile::Stock,
            1 => Pile::Waste,
            FOUNDATION..CELL => Pile::Foundation(index - FOUNDATION),
            CELL..COLUMN => Pile::Cell(index - CELL),
            _ if usize::from(index) < PILES => Pile::Column(index - COLUMN),
            _ => return None,
        })
    }

    /// The foundation of a suit in Klondike and FreeCell.
    #[must_use]
    pub fn of(suit: Suit) -> Pile {
        Pile::Foundation(suit as u8)
    }
}

/// A move. A card that comes to lie uncovered turns by itself, and so does a
/// finished run of Spider go to its foundation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Move {
    /// The top `count` cards of a pile go to another.
    Carry {
        /// Where from.
        from: Pile,
        /// Where to.
        to: Pile,
        /// How many, at least 1.
        count: u8,
    },
    /// Turns from the stock, deals Spider's next row, or takes the turned
    /// cards back as the stock.
    Stock,
    /// Takes two cards of the pyramid or the waste away, which make 13.
    Pair {
        /// One of the two, by pile number the lower.
        a: Pile,
        /// The other.
        b: Pile,
    },
}

/// A move is kept as three numbers, so that a long game fits its file: the
/// two piles and the count, which is 0 for a pair and, between the stock and
/// itself, for a turn of the stock.
impl Serialize for Move {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (from, to, count) = match *self {
            Move::Carry { from, to, count } => (from.index(), to.index(), count),
            Move::Pair { a, b } => (a.index(), b.index(), 0),
            Move::Stock => (0, 0, 0),
        };
        [from as u8, to as u8, count].serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Move {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Move, D::Error> {
        let [from, to, count] = <[u8; 3]>::deserialize(deserializer)?;
        let pile = |index| Pile::from_index(index).ok_or_else(|| D::Error::custom("no such pile"));
        Ok(match (from, to, count) {
            (0, 0, 0) => Move::Stock,
            (_, _, 0) => Move::Pair { a: pile(from)?, b: pile(to)? },
            _ => Move::Carry { from: pile(from)?, to: pile(to)?, count },
        })
    }
}
