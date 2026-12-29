// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where berries come to lie: only where a snake can get, and a golden one
//! only where a free way reaches it in time.

use dukui::Random;
use serde::{Deserialize, Serialize};

use super::choice::{GOLDEN_LEAST, GOLDEN_MOST};
use super::snake::Snake;
use super::{Board, Cell, Tile};

/// The golden berry that lies in the garden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Golden {
    pub(crate) cell: Cell,
    /// The moves it stays, of `of`.
    pub(crate) left: u32,
    pub(crate) of: u32,
}

impl Golden {
    /// What it is worth: falls from [`GOLDEN_MOST`] to [`GOLDEN_LEAST`] as
    /// its moves run out.
    pub(crate) fn worth(self) -> u32 {
        let falls = u64::from(GOLDEN_MOST - GOLDEN_LEAST);
        GOLDEN_LEAST + (falls * u64::from(self.left) / u64::from(self.of.max(1))) as u32
    }
}

/// Whether a berry may lie on `cell`: grass with no snake and no golden berry.
fn free(board: &Board, snakes: &[Snake], golden: Option<Golden>, cell: Cell) -> bool {
    board.tile(cell) == Tile::Ground
        && golden.is_none_or(|golden| golden.cell != cell)
        && snakes.iter().all(|snake| snake.body.iter().all(|part| part.cell != cell))
}

/// The fewest moves of any snake to every cell, around the bodies when
/// `around` and else through them.
fn nearest(board: &Board, snakes: &[Snake], around: bool) -> Vec<Option<u32>> {
    let places: Vec<bool> = if around {
        let each: Vec<Vec<bool>> = snakes.iter().map(|snake| snake.places(board, false)).collect();
        (0..board.len() * 2).map(|at| each.iter().any(|places| places[at])).collect()
    } else {
        vec![false; board.len() * 2]
    };
    let mut nearest: Vec<Option<u32>> = vec![None; board.len()];
    for snake in snakes {
        let head = snake.head();
        let reach = board.reach(head.cell, head.heading, snake.eaten, &|index, under| {
            places[index * 2 + usize::from(under)]
        });
        for (best, moves) in nearest.iter_mut().zip(reach) {
            *best = match (*best, moves) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
    }
    nearest
}

/// A cell for the next berry: one a free way leads to, or else, while the
/// bodies shut every way, one the board lets a snake reach once they have
/// moved on. None when no cell is left.
pub(crate) fn place(
    board: &Board,
    snakes: &[Snake],
    golden: Option<Golden>,
    random: &mut Random,
) -> Option<Cell> {
    [true, false].into_iter().find_map(|around| {
        let nearest = nearest(board, snakes, around);
        let cells: Vec<Cell> = board
            .cells()
            .filter(|&cell| {
                nearest[board.index(cell)].is_some() && free(board, snakes, golden, cell)
            })
            .collect();
        random.pick(&cells).copied()
    })
}

/// A cell for a golden berry that stays `moves` moves, or none when no free
/// way reaches any cell in that time.
pub(crate) fn place_golden(
    board: &Board,
    snakes: &[Snake],
    berry: Option<Cell>,
    moves: u32,
    random: &mut Random,
) -> Option<Cell> {
    let nearest = nearest(board, snakes, true);
    let cells: Vec<Cell> = board
        .cells()
        .filter(|&cell| {
            nearest[board.index(cell)].is_some_and(|far| far <= moves)
                && Some(cell) != berry
                && free(board, snakes, None, cell)
        })
        .collect();
    random.pick(&cells).copied()
}

/// Whether no cell of the board is left for a berry.
pub(crate) fn none_left(board: &Board, snakes: &[Snake], golden: Option<Golden>) -> bool {
    !board.cells().any(|cell| free(board, snakes, golden, cell))
}
