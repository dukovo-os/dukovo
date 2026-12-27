// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Seen`]: all a person may see of a game now. The painter, the words for a
//! screen reader and an AI client, and the terminal get this and nothing
//! else, so what a night hides stays hidden from all of them.

use super::choice::{MAZE_BERRIES, ROUND_BERRIES};
use super::{Cell, Direction, Game, Player, Status, Tile};
use crate::mazes;

/// How far the light of the head, a lamp or the berry reaches, in cells.
const LIGHT: u32 = 7;

/// A part of a snake as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// Where.
    pub cell: Cell,
    /// The way the snake went to get there.
    pub heading: Direction,
    /// Whether it is under a bridge.
    pub under: bool,
}

/// A snake as it is seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snake {
    /// Whose.
    pub player: Player,
    /// From the head to the tail.
    pub parts: Vec<Part>,
    /// The berries it ate on this board.
    pub eaten: u32,
    /// The rounds its player has won, of a game for two.
    pub rounds: u8,
}

/// The golden berry as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Golden {
    /// Where.
    pub cell: Cell,
    /// The moves it stays, of `of`.
    pub left: u32,
    /// The moves it stayed when it came.
    pub of: u32,
    /// The points it brings now.
    pub worth: u32,
}

/// The maze at hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Maze {
    /// From 1.
    pub number: u8,
    /// The tries left.
    pub tries: u8,
}

/// What a person may see of a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The cells across.
    pub columns: u8,
    /// The cells down.
    pub rows: u8,
    /// Whether the sides lead round.
    pub wraps: bool,
    /// Row by row; none for a cell in the dark.
    pub tiles: Vec<Option<Tile>>,
    /// Each gate seen, with how many berries it still waits for; 0 for an
    /// open one.
    pub gates: Vec<(Cell, u32)>,
    /// Leaf, and River in a game for two.
    pub snakes: Vec<Snake>,
    /// The berry.
    pub berry: Option<Cell>,
    /// The golden berry.
    pub golden: Option<Golden>,
    /// Where flowers opened, those in the light.
    pub flowers: Vec<Cell>,
    /// Where the game stands.
    pub status: Status,
    /// The points.
    pub score: u32,
    /// The berries eaten in this game, the golden ones apart.
    pub berries: u32,
    /// The golden berries eaten.
    pub golden_eaten: u32,
    /// The berries that clear the maze or win the round, if any do.
    pub wanted: Option<u32>,
    /// The maze, in the mazes.
    pub maze: Option<Maze>,
    /// The time the moves took, in milliseconds.
    pub played_ms: u64,
    /// Whether the game was ever played with help.
    pub helped: bool,
}

impl Game {
    /// What a person may see now.
    #[must_use]
    pub fn seen(&self) -> Seen {
        let board = &self.board;
        let dark =
            mazes::is_night(self.maze) && !self.glimpse && !matches!(self.status, Status::Over(_));
        let lights: Vec<Cell> = if dark {
            let lamps = board.cells().filter(|&cell| board.tile(cell) == Tile::Lamp);
            self.snakes.iter().map(|s| s.head().cell).chain(self.berry).chain(lamps).collect()
        } else {
            Vec::new()
        };
        let lit = |cell: Cell| {
            !dark
                || lights.iter().any(|light| {
                    let (x, y) = (cell.x.abs_diff(light.x), cell.y.abs_diff(light.y));
                    u32::from(x).pow(2) + u32::from(y).pow(2) <= LIGHT * LIGHT
                })
        };
        let eaten = self.snakes[0].eaten;
        let gates = board
            .cells()
            .filter(|&cell| lit(cell))
            .filter_map(|cell| match board.tile(cell) {
                Tile::Gate(after) => Some((cell, u32::from(after).saturating_sub(eaten))),
                _ => None,
            })
            .collect();
        let snakes = self
            .snakes
            .iter()
            .zip([Player::Leaf, Player::River])
            .map(|(snake, player)| Snake {
                player,
                parts: snake
                    .body
                    .iter()
                    .map(|p| Part { cell: p.cell, heading: p.heading, under: p.under })
                    .collect(),
                eaten: snake.eaten,
                rounds: self.rounds[player as usize],
            })
            .collect();
        let wanted = match self.choice {
            super::Choice::Two => Some(ROUND_BERRIES),
            super::Choice::Maze { .. } => Some(MAZE_BERRIES),
            _ => None,
        };
        Seen {
            columns: board.columns,
            rows: board.rows,
            wraps: board.wraps,
            tiles: board.cells().map(|cell| lit(cell).then(|| board.tile(cell))).collect(),
            gates,
            snakes,
            berry: self.berry,
            golden: self.golden.map(|golden| Golden {
                cell: golden.cell,
                left: golden.left,
                of: golden.of,
                worth: golden.worth(),
            }),
            flowers: self.flowers.iter().copied().filter(|&cell| lit(cell)).collect(),
            status: self.status,
            score: self.score,
            berries: self.berries,
            golden_eaten: self.golden_eaten,
            wanted,
            maze: (self.maze > 0).then_some(Maze { number: self.maze, tries: self.tries }),
            played_ms: self.played / 1000,
            helped: self.helped,
        }
    }
}
