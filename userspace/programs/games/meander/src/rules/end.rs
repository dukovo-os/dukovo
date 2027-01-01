// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why a game ended: what was hit, whether a way was still free, and else
//! how many moves ago the last chance was.

use serde::{Deserialize, Serialize};

use super::snake::Snake;
use super::{Board, Direction, Player};

/// How many moves back the last chance is looked for.
pub(crate) const MOVES_KEPT: usize = 40;

/// What a snake ran into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hit {
    /// The garden's wall.
    Edge,
    /// A hedge.
    Hedge,
    /// A stone.
    Stone,
    /// A pond.
    Water,
    /// A shut gate.
    Gate,
    /// A turnstile, against its way.
    Turnstile,
    /// A lamp's post.
    Lamp,
    /// Its own side.
    Itself,
    /// The other snake.
    Other,
}

/// Whether the snake could have gone on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    /// This way was still free.
    Free(Direction),
    /// There was no way out. The last chance was this many moves ago, or
    /// longer ago than the game looks back.
    Shut(Option<u32>),
}

/// A snake's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crash {
    /// What it ran into.
    pub hit: Hit,
    /// What it could have done.
    pub way: Way,
}

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    /// The snake ran into something.
    Crashed(Crash),
    /// The snake left no cell for a berry: the garden is won.
    Filled,
    /// The last maze is cleared.
    AllMazes,
    /// This player won the game for two.
    Won(Player),
}

/// What lies behind going `way`: how many cells can be reached from there,
/// and whether the tail is one of them. None when `way` runs into something
/// at once.
fn room(board: &Board, snake: &Snake, way: Direction) -> Option<(usize, bool)> {
    let head = snake.head();
    let to = board.go(head.cell, way, snake.eaten).ok()?;
    let places = snake.places(board, true);
    let taken = |index: usize, under: bool| places[index * 2 + usize::from(under)];
    if taken(board.index(to), board.tile(to).under(way)) {
        return None;
    }
    let reach = board.reach(to, way, snake.eaten, &taken);
    let tail = snake.body.back().is_some_and(|tail| reach[board.index(tail.cell)].is_some());
    Some((reach.iter().flatten().count(), tail))
}

/// The end of a `snake` that ran into `hit`.
pub(crate) fn crash(board: &Board, snake: &Snake, hit: Hit) -> Crash {
    let head = snake.head();
    let free = board
        .ways(head.cell, head.heading)
        .filter_map(|way| Some((room(board, snake, way)?, way)))
        .max_by_key(|&((cells, tail), _)| (tail, cells));
    let way = match free {
        Some((_, way)) => Way::Free(way),
        None => Way::Shut(last_chance(board, snake)),
    };
    Crash { hit, way }
}

/// How many moves ago there was a way to go on, found by taking the snake
/// back a move at a time. A way was one when the snake could have followed
/// its tail from there, or had room for twice its length: a blind lane that
/// merely holds the snake is none.
fn last_chance(board: &Board, snake: &Snake) -> Option<u32> {
    let mut then = snake.clone();
    for (ago, tail) in (1..).zip(snake.left.iter().rev()) {
        then.body.pop_front();
        then.body.extend(*tail);
        let head = then.head();
        let chance = board.ways(head.cell, head.heading).any(|way| {
            room(board, &then, way)
                .is_some_and(|(cells, tail)| tail || cells >= 2 * then.body.len())
        });
        if chance {
            return Some(ago);
        }
    }
    None
}
