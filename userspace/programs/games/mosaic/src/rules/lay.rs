// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Laying the mines. A board that needs no guess is laid by chance and then
//! solved from the first press. Where the solver can go no further, a mine is
//! moved onto or off a tile at the edge of what is open, and the solver goes
//! on. Once nothing is left, the board is solved again from the start, as a
//! mine moved late could have taken the ground from under an earlier step.

use dukui::Random;

use super::Grid;
use crate::solver::{Budget, Deducer, Known, View};

/// The steps laying one board may take. A step is about one number, pair or
/// three of them looked at. The worst of 200 boards of 40 by 24 with 240
/// mines takes a tenth of these, and the budget about a second.
pub(super) const STEPS: u64 = 40_000_000;

/// The mends after which a layout is given up for a fresh one.
const MENDS: u32 = 300;

/// The mines anywhere but on the tile at `start` and those around it.
pub(super) fn anywhere(grid: Grid, mines: u16, start: usize, random: &mut Random) -> Vec<bool> {
    let mut free: Vec<usize> = (0..grid.len())
        .filter(|&tile| tile != start && !grid.around(start).any(|near| near == tile))
        .collect();
    random.shuffle(&mut free);
    let mut laid = vec![false; grid.len()];
    for &tile in free.iter().take(usize::from(mines)) {
        laid[tile] = true;
    }
    laid
}

/// Mines with which the board can be cleared from `start` by reasoning, or
/// none when the budget ends or the laying is stopped.
pub(super) fn without_a_guess(
    grid: Grid,
    mines: u16,
    start: usize,
    random: &mut Random,
    budget: &mut Budget<'_>,
) -> Option<Vec<bool>> {
    while !budget.is_spent() {
        let mut laid = anywhere(grid, mines, start, random);
        let mut solving = Solving::new(grid, mines, start, &laid);
        let mut fresh = true;
        for _ in 0..MENDS {
            if solving.go_on(&laid, budget) {
                if fresh {
                    return Some(laid);
                }
                solving = Solving::new(grid, mines, start, &laid);
                fresh = true;
            } else if budget.is_spent() || !solving.mend(&mut laid, random) {
                break;
            } else {
                fresh = false;
            }
        }
    }
    None
}

/// The number of mines around the tile at `at`.
fn number(grid: Grid, laid: &[bool], at: usize) -> u8 {
    // At most eight.
    grid.around(at).filter(|&near| laid[near]).count() as u8
}

/// A board as far as the solver has come.
struct Solving {
    view: View,
    /// The safe tiles still closed.
    left: usize,
}

impl Solving {
    fn new(grid: Grid, mines: u16, start: usize, laid: &[bool]) -> Solving {
        let view = View { grid, mines, tiles: vec![Known::Closed; grid.len()] };
        let mut solving = Solving { view, left: grid.len() - usize::from(mines) };
        solving.open(laid, start);
        solving
    }

    fn open(&mut self, laid: &[bool], from: usize) {
        let mut waiting = vec![from];
        while let Some(at) = waiting.pop() {
            if self.view.tiles[at] != Known::Closed {
                continue;
            }
            let around = number(self.view.grid, laid, at);
            self.view.tiles[at] = Known::Open(around);
            self.left -= 1;
            if around == 0 {
                waiting.extend(self.view.grid.around(at));
            }
        }
    }

    /// Solves until the board is clear, which answers true, or stuck.
    fn go_on(&mut self, laid: &[bool], budget: &mut Budget<'_>) -> bool {
        while self.left > 0 {
            let found = Deducer::next(&self.view, budget);
            if found.is_empty() {
                return false;
            }
            for (at, mine) in found {
                if mine {
                    self.view.tiles[at] = Known::Mine;
                } else {
                    self.open(laid, at);
                }
            }
        }
        true
    }

    /// Moves one mine onto or off a closed tile beside an open one, and
    /// brings the open numbers up to date. The other end of the move is a
    /// tile beside no open one, where nothing shows it, if there is one.
    /// False when there is no such move. The clearing is open from the start,
    /// so no mine moves into it.
    fn mend(&mut self, laid: &mut [bool], random: &mut Random) -> bool {
        let grid = self.view.grid;
        let (mut edge, mut far) = (Vec::new(), Vec::new());
        for at in 0..grid.len() {
            if self.view.tiles[at] != Known::Closed {
                continue;
            }
            if grid.around(at).any(|near| matches!(self.view.tiles[near], Known::Open(_))) {
                edge.push(at);
            } else {
                far.push(at);
            }
        }
        let Some(&from) = random.pick(&edge) else { return false };
        let other = |pool: &[usize]| -> Vec<usize> {
            pool.iter().copied().filter(|&at| laid[at] != laid[from]).collect()
        };
        let mut pool = other(&far);
        if pool.is_empty() {
            pool = other(&edge);
        }
        let Some(&to) = random.pick(&pool) else { return false };
        laid.swap(from, to);
        for at in grid.around(from).chain(grid.around(to)) {
            if let Known::Open(shown) = &mut self.view.tiles[at] {
                *shown = number(grid, laid, at);
            }
        }
        true
    }
}
