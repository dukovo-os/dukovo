// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Gardens that stand still: the pictures on the pages.
//!
//! A [`Still`] is put together by hand, or is a maze as it is before a game.
//! [`picture`] shows one as an element of a page.

use std::cmp::Ordering;

use dukui::Canvas;
use dukui::layout::Size;
use dukui::prelude::canvas;
use dukui::render::Painter;
use dukui::style::Token;

use super::{Contrast, Easel, Field, Gate, Gliding, Golden, Look, Moment, Plan};
use crate::mazes;
use crate::rules::seen::Part;
use crate::rules::{Board, Cell, Direction, Player, Snake, Tile};

/// A place in a garden: its column and row.
pub(crate) type Place = (u8, u8);

/// A garden and what is in it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Still {
    pub(crate) plan: Plan,
    snakes: Vec<(Player, Vec<Part>)>,
    berry: Option<Cell>,
    golden: Option<Golden>,
    flowers: Vec<Cell>,
    gates: Vec<Gate>,
    /// How much of its last move each snake has done.
    pub(crate) done: f64,
    /// How dark it is, from 0 to 1.
    pub(crate) dark: f64,
    /// The length of a cell's side; none for as large as the view allows.
    pub(crate) cell: Option<f64>,
}

impl Still {
    /// That of `plan`, with its gates shut.
    pub(crate) fn of(plan: Plan) -> Still {
        let gate = |cell| match plan.board.tile(cell) {
            Tile::Gate(after) => {
                Some(Gate { cell, after: after.into(), left: after.into(), open: 0.0 })
            }
            _ => None,
        };
        Still {
            gates: plan.board.cells().filter_map(gate).collect(),
            plan,
            snakes: Vec::new(),
            berry: None,
            golden: None,
            flowers: Vec::new(),
            done: 1.0,
            dark: 0.0,
            cell: None,
        }
    }

    /// An open garden.
    pub(crate) fn open(columns: u8, rows: u8) -> Still {
        Still::of(Plan { board: Board::open(columns, rows, false), night: false })
    }

    /// The maze of `number`, or an open garden for a number with none.
    pub(crate) fn maze(number: u8) -> Still {
        match mazes::maze(number) {
            Ok(maze) => Still::of(Plan { board: maze.board, night: mazes::is_night(number) }),
            Err(_) => Still::open(28, 20),
        }
    }

    /// Cells of `side` pixels, in place of as large ones as fit.
    pub(crate) fn cells_of(mut self, side: f64) -> Still {
        self.cell = Some(side);
        self
    }

    /// Puts `tile` on `columns` by `rows` cells from `corner` on.
    pub(crate) fn stand(mut self, tile: Tile, corner: Place, (columns, rows): Place) -> Still {
        for y in corner.1..corner.1 + rows {
            for x in corner.0..corner.0 + columns {
                let at = self.plan.board.index(Cell { x, y });
                self.plan.board.tiles[at] = tile;
            }
        }
        self
    }

    /// A snake along `corners`, from its tail to its head.
    pub(crate) fn snake(self, player: Player, corners: &[Place]) -> Still {
        let parts = lying(corners);
        self.with(player, parts)
    }

    /// A snake of these parts, from its head to its tail.
    pub(crate) fn with(mut self, player: Player, mut parts: Vec<Part>) -> Still {
        for part in &mut parts {
            part.under = self.plan.board.tile(part.cell).under(part.heading);
        }
        self.snakes.push((player, parts));
        self
    }

    /// The snake of a game that begins, with its head at `head`.
    pub(crate) fn waiting(self, head: Cell, heading: Direction) -> Still {
        let snake = Snake::new(&self.plan.board, head, heading);
        let parts = snake.body.iter().map(|part| Part { cell: part.cell, heading, under: false });
        let parts = parts.collect();
        self.with(Player::Leaf, parts)
    }

    pub(crate) fn berry(mut self, (x, y): Place) -> Still {
        self.berry = Some(Cell { x, y });
        self
    }

    /// A golden berry with `left` of its time.
    pub(crate) fn golden(mut self, (x, y): Place, left: f64) -> Still {
        self.golden = Some(Golden { cell: Cell { x, y }, left, grown: 1.0 });
        self
    }

    pub(crate) fn flowers(mut self, places: &[Place]) -> Still {
        self.flowers.extend(places.iter().map(|&(x, y)| Cell { x, y }));
        self
    }

    /// Its gates as they are after `eaten` berries.
    #[cfg(test)]
    pub(crate) fn eaten(mut self, eaten: u32) -> Still {
        for gate in &mut self.gates {
            gate.left = gate.after.saturating_sub(eaten);
            gate.open = f64::from(u8::from(gate.left == 0));
        }
        self
    }

    /// Draws it in a view of `size`.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, size: Size, look: Look) {
        let board = &self.plan.board;
        let field = match self.cell {
            Some(side) => Field::of_cells(board, size, side, painter.scale()),
            None => Field::new(board, size, 0.0, painter.scale()),
        };
        let snakes: Vec<Gliding<'_>> = self
            .snakes
            .iter()
            .map(|(player, parts)| Gliding {
                done: self.done,
                left: parts.last().copied(),
                ..Gliding::still(*player, parts)
            })
            .collect();
        Easel::new(field, look).draw(
            painter,
            &Moment {
                plan: &self.plan,
                snakes: &snakes,
                berry: self.berry.map(|berry| (berry, 1.0)),
                golden: self.golden,
                gates: &self.gates,
                flowers: &self.flowers,
                opened: 1.0,
                dark: self.dark,
            },
        );
    }
}

/// The parts of a snake that lies along `corners`, from its tail to its
/// head: the head is the first part.
pub(crate) fn lying(corners: &[Place]) -> Vec<Part> {
    let way = |from: u8, to: u8, on, back| match from.cmp(&to) {
        Ordering::Less => Some(on),
        Ordering::Greater => Some(back),
        Ordering::Equal => None,
    };
    let mut parts = Vec::new();
    for pair in corners.windows(2) {
        let ((x, y), to) = (pair[0], pair[1]);
        let heading = way(x, to.0, Direction::Right, Direction::Left)
            .or(way(y, to.1, Direction::Down, Direction::Up))
            .unwrap_or(Direction::Right);
        let cells: Vec<Place> = match heading {
            Direction::Right => (x..=to.0).map(|x| (x, y)).collect(),
            Direction::Left => (to.0..=x).rev().map(|x| (x, y)).collect(),
            Direction::Down => (y..=to.1).map(|y| (x, y)).collect(),
            Direction::Up => (to.1..=y).rev().map(|y| (x, y)).collect(),
        };
        // A corner belongs to the way that comes to it.
        let new = usize::from(!parts.is_empty());
        let part = |&(x, y): &Place| Part { cell: Cell { x, y }, heading, under: false };
        parts.extend(cells.iter().skip(new).map(part));
    }
    parts.reverse();
    parts
}

/// An element that shows the garden `make` gives for the size it has. It is
/// drawn again when `key` changes, and needs a description for the reader.
pub(crate) fn picture<C, K: PartialEq + Clone + 'static>(
    key: &K,
    make: impl Fn(Size) -> Still + 'static,
) -> Canvas<C> {
    picture_beside_words(key, move |size, _| make(size))
}

/// The same for a garden with words over it: `make` is told, too, whether
/// they are read from right to left, and so begin at the right.
pub(crate) fn picture_beside_words<C, K: PartialEq + Clone + 'static>(
    key: &K,
    make: impl Fn(Size, bool) -> Still + 'static,
) -> Canvas<C> {
    canvas(move |painter, cx| {
        let contrast = || Contrast {
            ground: cx.color(Token::Background),
            ink: cx.color(Token::Text),
            mark: cx.color(Token::Accent),
        };
        make(cx.size(), cx.right_to_left()).draw(
            painter,
            cx.size(),
            Look::of(cx.scheme(), contrast),
        );
    })
    .redraw_when(key)
}
