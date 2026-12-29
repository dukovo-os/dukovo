// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A snake: its body from the head, the turns that wait, and what it ate.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::{Board, Cell, Direction};

/// The length a snake starts with.
pub(crate) const START_LENGTH: u8 = 4;
/// How many turns wait, so that a quick pair of presses is not lost.
pub(crate) const MOST_TURNS: usize = 2;

/// Which snake. A game for one is Leaf's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Player {
    /// The green snake.
    Leaf,
    /// The blue snake.
    River,
}

/// A part of a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Segment {
    pub(crate) cell: Cell,
    /// The way the snake went to get here.
    pub(crate) heading: Direction,
    /// Whether this part is under a bridge.
    pub(crate) under: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Snake {
    /// The head first; never empty.
    pub(crate) body: VecDeque<Segment>,
    pub(crate) turns: VecDeque<Direction>,
    /// The berries eaten on the board at hand.
    pub(crate) eaten: u32,
    /// For each of the last moves, the newest last, the tail it left, or none
    /// for a move that grew.
    pub(crate) left: VecDeque<Option<Segment>>,
}

impl Snake {
    /// A snake of [`START_LENGTH`] with its head on `head`, going `heading`,
    /// its body in the cells behind.
    pub(crate) fn new(board: &Board, head: Cell, heading: Direction) -> Snake {
        let mut at = head;
        let mut body = VecDeque::new();
        for _ in 0..START_LENGTH {
            body.push_back(Segment { cell: at, heading, under: false });
            // A start's body lies on the board, as the maze reader checks.
            at = board.next(at, heading.back()).unwrap_or(at);
        }
        Snake { body, turns: VecDeque::new(), eaten: 0, left: VecDeque::new() }
    }

    pub(crate) fn head(&self) -> Segment {
        self.body[0]
    }

    /// Whether a part lies on the cell of `index`, under a bridge or not.
    /// With `tail_leaves`, the last part no longer counts.
    pub(crate) fn lies_on(
        &self,
        board: &Board,
        index: usize,
        under: bool,
        tail_leaves: bool,
    ) -> bool {
        let parts = self.body.len() - usize::from(tail_leaves);
        self.body
            .iter()
            .take(parts)
            .any(|part| board.index(part.cell) == index && part.under == under)
    }

    /// The places the body holds, for a search: two a cell, the second under
    /// a bridge.
    pub(crate) fn places(&self, board: &Board, tail_leaves: bool) -> Vec<bool> {
        let mut places = vec![false; board.len() * 2];
        let parts = self.body.len() - usize::from(tail_leaves);
        for part in self.body.iter().take(parts) {
            places[board.index(part.cell) * 2 + usize::from(part.under)] = true;
        }
        places
    }
}
