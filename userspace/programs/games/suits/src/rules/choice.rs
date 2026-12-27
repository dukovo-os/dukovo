// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The five solitaires and what a person chooses for each.

use dukui::Random;
use dukui::prelude::*;
use serde::{Deserialize, Serialize};

/// The highest number of a FreeCell deal.
pub const FREECELL_DEALS: u64 = 999_999;

/// One of the five solitaires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandArg)]
pub enum Kind {
    /// Seven columns, built down in turn red and black.
    Klondike,
    /// Eight runs from king to ace.
    Spider,
    /// Every card open, and cells to think with.
    FreeCell,
    /// Three peaks, one up or one down.
    TriPeaks,
    /// Pairs that make thirteen.
    Pyramid,
}

/// The five, in the order the home page and today's deal go through them.
pub const KINDS: [Kind; 5] =
    [Kind::Klondike, Kind::Spider, Kind::FreeCell, Kind::TriPeaks, Kind::Pyramid];

impl Kind {
    /// The solitaire of `day`'s deal: they take turns by the day of the year,
    /// from the last one on, so that the year begins with a short game.
    #[must_use]
    pub fn of_day(day: Date) -> Kind {
        let first = Date::new(day.year(), 1, 1).unwrap_or(day);
        KINDS[usize::try_from((first.days_until(day) + 4).rem_euclid(5)).unwrap_or(0)]
    }
}

/// The cards Klondike turns at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Draw {
    /// One card.
    #[default]
    One,
    /// Three cards, of which the top one can be played.
    Three,
}

/// The suits of Spider's 104 cards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum SpiderSuits {
    /// Spades alone.
    #[default]
    One,
    /// Spades and hearts.
    Two,
    /// All four.
    Four,
}

/// FreeCell's free cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Cells {
    /// Four.
    #[default]
    Four,
    /// Three.
    Three,
    /// Two.
    Two,
}

/// How often Pyramid's stock is gone through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Passes {
    /// Once.
    One,
    /// Three times.
    #[default]
    Three,
    /// As often as wanted.
    Unlimited,
}

/// A solitaire with its choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// Klondike.
    Klondike {
        /// The cards turned at once.
        draw: Draw,
        /// Whether only deals that can be won are dealt.
        winnable: bool,
        /// Whether the standard points are counted.
        points: bool,
    },
    /// Spider.
    Spider {
        /// The suits.
        suits: SpiderSuits,
    },
    /// FreeCell.
    FreeCell {
        /// The free cells.
        cells: Cells,
    },
    /// TriPeaks.
    TriPeaks {
        /// Whether a king and an ace are one apart.
        wrap: bool,
    },
    /// Pyramid.
    Pyramid {
        /// The times through the stock.
        passes: Passes,
    },
}

impl Choice {
    /// The first choices of `kind`.
    #[must_use]
    pub fn first(kind: Kind) -> Choice {
        match kind {
            Kind::Klondike => {
                Choice::Klondike { draw: Draw::default(), winnable: true, points: true }
            }
            Kind::Spider => Choice::Spider { suits: SpiderSuits::default() },
            Kind::FreeCell => Choice::FreeCell { cells: Cells::default() },
            Kind::TriPeaks => Choice::TriPeaks { wrap: true },
            Kind::Pyramid => Choice::Pyramid { passes: Passes::default() },
        }
    }

    /// The solitaire.
    #[must_use]
    pub fn kind(self) -> Kind {
        match self {
            Choice::Klondike { .. } => Kind::Klondike,
            Choice::Spider { .. } => Kind::Spider,
            Choice::FreeCell { .. } => Kind::FreeCell,
            Choice::TriPeaks { .. } => Kind::TriPeaks,
            Choice::Pyramid { .. } => Kind::Pyramid,
        }
    }
}

/// A deal by its choices and number. The same deal has the same cards on
/// every computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deal {
    /// The solitaire and its choices.
    pub choice: Choice,
    /// The number the cards follow from; FreeCell's is 1 to
    /// [`FREECELL_DEALS`].
    pub number: u64,
}

impl Deal {
    /// A deal of `choice` with the next number `random` draws.
    #[must_use]
    pub fn draw(choice: Choice, random: &mut Random) -> Deal {
        let number = if choice.kind() == Kind::FreeCell {
            u64::from(random.below(FREECELL_DEALS as u32)) + 1
        } else {
            u64::from(random.below(u32::MAX))
        };
        Deal { choice, number }
    }

    /// Whether the number is one the solitaire deals.
    #[must_use]
    pub fn is_sound(self) -> bool {
        self.choice.kind() != Kind::FreeCell || (1..=FREECELL_DEALS).contains(&self.number)
    }
}
