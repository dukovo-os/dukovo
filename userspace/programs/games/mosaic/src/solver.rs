// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Proofs about closed tiles from what is seen of a board, and nothing else:
//! the solver is given a [`View`], which holds no mine that a person was not
//! shown.
//!
//! [`prove`] finds the tiles that are certainly safe or certainly mines by
//! the rules a person can follow ([`Rule`]), each with its [`Step`]s.
//! [`odds`] searches every way the mines can lie, which also finds what no
//! such rule does and says how likely each tile is to be a mine.
//!
//! All work is counted in steps of a [`Budget`], never in time, so the same
//! view gives the same answer on every computer.
//!
//! A flag of the person's is a closed tile to the solver, as it may be wrong.
//! When a proof or a likelihood looks wrong, print the view and check it
//! against every way of laying the mines, as the tests do.

mod big;
mod deduce;
mod odds;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};

use crate::rules::seen::{Seen, Tile};
use crate::rules::{Cell, Grid};

pub(crate) use deduce::Deducer;
pub use odds::{Odds, odds};

/// What is known of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// Nothing: the tile is closed.
    Closed,
    /// A mine the game has shown, which has its own flag.
    Mine,
    /// Open, with the number of mines around it.
    Open(u8),
}

/// A board as far as it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The board's shape.
    pub grid: Grid,
    /// The mines on the board.
    pub mines: u16,
    /// Row by row.
    pub tiles: Vec<Known>,
}

impl From<&Seen> for View {
    fn from(seen: &Seen) -> View {
        let tiles = seen.tiles.iter().map(|&tile| match tile {
            Tile::Open(number) => Known::Open(number),
            Tile::Marked => Known::Mine,
            // What a loss shows is not what was known before it.
            Tile::Closed | Tile::Flagged | Tile::Mine | Tile::Blown | Tile::Wrong => Known::Closed,
        });
        View { grid: seen.size.grid(), mines: seen.size.mines(), tiles: tiles.collect() }
    }
}

/// The steps a search may take, and a flag by which another thread stops it.
#[derive(Debug)]
pub struct Budget<'a> {
    left: u64,
    stop: &'a AtomicBool,
}

impl<'a> Budget<'a> {
    /// A budget of `steps`, ended early once `stop` is set.
    #[must_use]
    pub fn new(steps: u64, stop: &'a AtomicBool) -> Budget<'a> {
        Budget { left: steps, stop }
    }

    /// Takes `steps` from the budget, and answers whether it held them.
    pub(crate) fn spend(&mut self, steps: u64) -> bool {
        match self.left.checked_sub(steps) {
            Some(left) if !self.stop.load(Ordering::Relaxed) => {
                self.left = left;
                true
            }
            _ => {
                self.left = 0;
                false
            }
        }
    }

    /// The steps not yet taken.
    #[cfg(test)]
    pub(crate) fn left(&self) -> u64 {
        self.left
    }

    /// Whether the budget ended or the search was stopped.
    #[must_use]
    pub fn is_spent(&self) -> bool {
        self.left == 0 || self.stop.load(Ordering::Relaxed)
    }
}

/// The kind of reasoning of a step, the simplest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    /// One number: its mines are all found, or every closed tile around it
    /// is one.
    One,
    /// Two numbers, by what one touches and the other doesn't.
    Two,
    /// Three numbers in the same way.
    Three,
    /// The mines left on the whole board, less those the step's numbers
    /// hold in tiles of their own.
    Count,
    /// Every way the mines left can lie agrees. The step's numbers are those
    /// linked with its tiles. No shorter reason was found.
    AllWays,
}

/// One piece of reasoning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// How.
    pub rule: Rule,
    /// The open numbers it stands on.
    pub numbers: Vec<Cell>,
    /// The tiles it shows to be mines.
    pub mines: Vec<Cell>,
    /// The tiles it shows to be safe.
    pub safe: Vec<Cell>,
    /// For [`Rule::Count`], the tiles already known to be mines, which are
    /// taken from the board's mines; empty for the other rules.
    pub counted: Vec<Cell>,
}

/// A closed tile about which something is certain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    /// The tile.
    pub cell: Cell,
    /// Whether it is a mine; it is safe otherwise.
    pub mine: bool,
    /// The reasoning, each step standing on the numbers it names and on what
    /// the steps before it showed. The last one is about the tile.
    pub steps: Vec<Step>,
}

/// Every tile the rules can be certain of, the shortest reason first. A
/// budget that ends gives the proofs found until then.
#[must_use]
pub fn prove(view: &View, budget: &mut Budget<'_>) -> Vec<Proof> {
    let mut deducer = Deducer::new(view);
    deducer.run_for_reasons(budget);
    deducer.proofs()
}
