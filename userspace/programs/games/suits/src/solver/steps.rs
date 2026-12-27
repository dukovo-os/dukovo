// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps a search takes from a table, the best looking first.
//!
//! A step is a move, in Klondike with the turns of the stock that bring its
//! card to the top: a turn alone changes nothing, so the search does not
//! stop at one. What is left out here gives a position that another step
//! gives, or one that can never be won: that is what lets a finished search
//! say that a game cannot be won.

use crate::rules::{Choice, Draw, Move, Table};

mod columns;
mod peaks;
mod worth;

/// A move, after so many turns of the stock.
#[derive(Clone, Copy, Debug)]
pub(super) struct Step {
    turns: u8,
    mv: Move,
}

impl Step {
    pub(super) fn plain(mv: Move) -> Step {
        Step { turns: 0, mv }
    }

    pub(super) fn make(self, table: &mut Table) {
        for _ in 0..self.turns {
            table.make(Move::Stock, &mut |_| {});
        }
        table.make(self.mv, &mut |_| {});
    }

    /// The moves the step is.
    pub(super) fn moves(self, out: &mut Vec<Move>) {
        out.extend(std::iter::repeat_n(Move::Stock, usize::from(self.turns)));
        out.push(self.mv);
    }
}

/// The order in which positions that wait are taken up, the highest first:
/// how near the table looks to being won, less a little for each step it took
/// to get there. TriPeaks and Pyramid, which a search goes through whole,
/// take up the deepest first.
pub(super) fn promise(table: &Table, depth: u32) -> i64 {
    let depth = i64::from(depth);
    match table.choice() {
        Choice::Klondike { .. } => i64::from(worth::klondike(table)) - 10 * depth,
        Choice::FreeCell { .. } => i64::from(worth::freecell(table)) - 10 * depth,
        Choice::Spider { .. } => i64::from(worth::spider(table)),
        Choice::TriPeaks { .. } | Choice::Pyramid { .. } => depth,
    }
}

/// Adds the steps of `table` to `out`, the best looking first.
pub(super) fn of(table: &Table, out: &mut Vec<Step>) {
    if table.won() {
        return;
    }
    let mut ranked = Vec::new();
    match table.choice() {
        Choice::Klondike { draw, .. } => columns::klondike(table, draw == Draw::One, &mut ranked),
        Choice::FreeCell { .. } => columns::freecell(table, &mut ranked),
        Choice::Spider { .. } => columns::spider(table, &mut ranked),
        Choice::TriPeaks { .. } => peaks::tripeaks(table, &mut ranked),
        Choice::Pyramid { .. } => peaks::pyramid(table, &mut ranked),
    }
    // Stable, so equal ranks keep the order the rules list them in.
    ranked.sort_by_key(|&(rank, _)| std::cmp::Reverse(rank));
    out.extend(ranked.into_iter().map(|(_, step)| step));
}
