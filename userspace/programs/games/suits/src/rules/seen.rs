// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Seen`]: all a person may see of a table now. The painter, the words for
//! a screen reader and an AI client get this and nothing else, so a card face
//! down stays hidden from all of them, and one turned and then undone is
//! hidden again. Once a game is won, everything is seen.

use super::table::{self, Table};
use super::{Card, Choice, Draw, Kind, Pile, pyramid, tripeaks};

/// A pile as it is seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenPile {
    /// Which.
    pub pile: Pile,
    /// The cards under the shown ones that show no face: face down, or
    /// covered by the turned cards on them.
    pub hidden: u8,
    /// The cards whose faces show, the top one last.
    pub cards: Vec<Card>,
    /// Whether another place of the peaks or the pyramid lies on it.
    pub covered: bool,
}

/// What a person may see of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The solitaire and its choices.
    pub choice: Choice,
    /// Every pile of the solitaire, the empty ones too, in the order of
    /// their numbers.
    pub piles: Vec<SeenPile>,
    /// The points, where the game counts them.
    pub points: Option<u32>,
    /// TriPeaks' run: the cards played since the last turn of the stock.
    pub run: u8,
    /// The times the turned cards may still become the stock; none without
    /// end. Pyramid alone limits it.
    pub passes_left: Option<u32>,
    /// The cards that still have to go: those not on a foundation, or those
    /// of the peaks or pyramid.
    pub left: u8,
    /// Spider's finished runs.
    pub runs: u8,
    /// Whether the game is won.
    pub won: bool,
}

impl Table {
    /// What a person may see now.
    #[must_use]
    pub fn seen(&self) -> Seen {
        let kind = self.choice.kind();
        let won = self.won();
        // Under the turned card is the one turned before it, whose face a
        // person sees as soon as the upper one is lifted.
        let fan = match self.choice {
            Choice::Klondike { draw: Draw::Three, .. } => 3,
            _ => 2,
        };
        let piles: Vec<SeenPile> = self
            .piles()
            .into_iter()
            .map(|pile| {
                let cards = self.pile(pile);
                let shown = match pile {
                    _ if won => cards.len(),
                    Pile::Waste => cards.len().min(fan),
                    _ => cards.len() - usize::from(self.down(pile)),
                };
                let covered = match (kind, pile) {
                    (Kind::TriPeaks, Pile::Column(n)) => !tripeaks::uncovered(self, n),
                    (Kind::Pyramid, Pile::Column(n)) => !pyramid::uncovered(self, n),
                    _ => false,
                };
                SeenPile {
                    pile,
                    hidden: (cards.len() - shown) as u8,
                    cards: cards[cards.len() - shown..].to_vec(),
                    covered: covered && !cards.is_empty(),
                }
            })
            .collect();
        let points = match self.choice {
            Choice::Klondike { points: true, .. }
            | Choice::TriPeaks { .. }
            | Choice::Pyramid { .. } => Some(self.points),
            _ => None,
        };
        let count = |wanted: fn(Pile) -> bool| {
            piles.iter().filter(|p| wanted(p.pile)).map(|p| self.len(p.pile)).sum::<u8>()
        };
        let left = match kind {
            Kind::TriPeaks | Kind::Pyramid => count(|pile| matches!(pile, Pile::Column(_))),
            _ => count(|pile| !matches!(pile, Pile::Foundation(_))),
        };
        let runs = if kind == Kind::Spider {
            (0..8).filter(|&n| self.len(Pile::Foundation(n)) > 0).count() as u8
        } else {
            0
        };
        let passes_left = match self.choice {
            Choice::Pyramid { passes } => table::passes_left(passes, self.redeals),
            _ => None,
        };
        Seen { choice: self.choice, piles, points, run: self.run, passes_left, left, runs, won }
    }
}

impl Seen {
    /// What is seen of `pile`, if the solitaire has it.
    #[must_use]
    pub fn pile(&self, pile: Pile) -> Option<&SeenPile> {
        self.piles.iter().find(|seen| seen.pile == pile)
    }
}
