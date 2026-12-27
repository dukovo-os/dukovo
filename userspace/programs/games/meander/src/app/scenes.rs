// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures on the pages: the garden behind them, the four ways to play
//! and a maze.

use dukui::Canvas;

use crate::draw::{Place, Still, picture, picture_beside_words};
use crate::mazes;
use crate::preferences::Mode;
use crate::rules::{Player, Tile};

/// A cell of the garden behind a page, and the least hedge round it.
const CELL: f64 = 24.0;
const HEDGE: f64 = 24.0;
/// The columns and rows of the window the garden behind a page was drawn
/// for.
const DRAWN: Place = (36, 22);
/// A cell of a way's picture.
const WAY_CELL: f64 = 22.0;

/// The cells of the garden behind a page along a side of this `length`.
fn cells(length: f64) -> u8 {
    ((length - 2.0 * HEDGE) / CELL).floor().clamp(4.0, 200.0) as u8
}

/// How far the hedge reaches into a page of this `height` from its top: the
/// garden has whole cells, and the hedge what is left.
pub(super) fn hedge(height: f64) -> f64 {
    ((height - CELL * f64::from(cells(height))) / 2.0).max(HEDGE)
}

/// The garden behind the pages, as large as the window: a snake and a berry
/// at its top where they leave room for the page's title.
pub(super) fn behind<C>(plain: bool) -> Canvas<C> {
    picture_beside_words(&plain, move |size, mirrored| {
        let (columns, rows) = (cells(size.width), cells(size.height));
        let garden = Still::open(columns, rows).cells_of(CELL);
        if plain || columns < 30 || rows < 6 {
            return garden;
        }
        // What was drawn for a window of 36 columns keeps its place from the
        // end side in a narrower one, and from the middle in a wider one.
        let moved = i16::from(columns) - i16::from(DRAWN.0);
        let moved = if moved > 0 { moved / 2 } else { moved };
        let at = |(x, y): Place| {
            let across = (i16::from(x) + moved).clamp(0, i16::from(columns) - 1) as u8;
            (if mirrored { columns - 1 - across } else { across }, y)
        };
        let low = |(x, up): Place| at((x, rows - 1 - up));
        garden
            .stand(Tile::Lamp, at((29, 0)), (1, 1))
            .snake(Player::Leaf, &[(13, 2), (17, 2), (17, 1), (20, 1), (20, 0), (24, 0)].map(at))
            .berry(at((27, 1)))
            .flowers(&[
                at((33, 1)),
                low((30, 1)),
                at((11, 1)),
                at((17, 0)),
                low((25, 1)),
                low((22, 1)),
            ])
    })
}

/// The garden of a game that is played elsewhere, as large as the window.
pub(super) fn elsewhere<C>() -> Canvas<C> {
    picture(&(), move |size| {
        let (columns, rows) = (cells(size.width), cells(size.height));
        let garden = Still::open(columns, rows).cells_of(CELL);
        if columns < 14 || rows < 6 {
            return garden;
        }
        let side = (columns - 14) / 2;
        let at = |(x, y): Place| (x + side, y);
        garden
            .snake(Player::Leaf, &[(3, 4), (3, 1), (8, 1), (8, 3)].map(at))
            .berry(at((13, 3)))
            .flowers(&[at((2, 2)), at((12, 1))])
    })
}

/// The picture of a way to play.
pub(super) fn way<C>(mode: Mode) -> Canvas<C> {
    picture(&mode, move |_| {
        let garden = Still::open(9, 5).cells_of(WAY_CELL);
        match mode {
            Mode::Classic => {
                garden.snake(Player::Leaf, &[(1, 4), (1, 2), (4, 2), (4, 1), (5, 1)]).berry((7, 3))
            }
            Mode::Mazes => garden
                .stand(Tile::Hedge, (2, 0), (1, 3))
                .stand(Tile::Hedge, (5, 2), (1, 3))
                .stand(Tile::Water, (6, 0), (3, 2))
                .snake(Player::Leaf, &[(0, 4), (3, 4), (3, 2)])
                .berry((7, 3)),
            Mode::Today => garden
                .stand(Tile::Stone, (3, 1), (1, 1))
                .stand(Tile::Stone, (6, 3), (1, 1))
                .snake(Player::Leaf, &[(0, 1), (2, 1), (2, 3), (4, 3)])
                .golden((7, 1), 0.7)
                .flowers(&[(1, 3)]),
            Mode::Two => garden
                .snake(Player::Leaf, &[(0, 1), (3, 1)])
                .snake(Player::River, &[(8, 3), (5, 3)])
                .berry((4, 2)),
        }
    })
}

/// The maze of `number` as it lies, with its snake at the start.
pub(super) fn maze<C>(number: u8) -> Canvas<C> {
    picture(&number, move |_| {
        let garden = Still::maze(number);
        let Ok(maze) = mazes::maze(number) else { return garden };
        garden.waiting(maze.start, maze.heading)
    })
}

/// What How to play tells, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lesson {
    Turn,
    Eat,
    Golden,
    Mazes,
    Two,
}

impl Lesson {
    pub(super) const ALL: [Lesson; 5] =
        [Lesson::Turn, Lesson::Eat, Lesson::Golden, Lesson::Mazes, Lesson::Two];
}

/// The picture of a lesson.
pub(super) fn lesson<C>(lesson: Lesson) -> Canvas<C> {
    picture(&lesson, move |_| {
        let garden = Still::open(6, 4).cells_of(LESSON_CELL);
        match lesson {
            Lesson::Turn => garden.snake(Player::Leaf, &[(1, 3), (1, 1), (4, 1)]),
            Lesson::Eat => garden
                .snake(Player::Leaf, &[(0, 2), (3, 2)])
                .berry((5, 2))
                .flowers(&[(1, 0), (4, 0)]),
            Lesson::Golden => garden.golden((3, 1), 0.7).snake(Player::Leaf, &[(0, 3), (3, 3)]),
            Lesson::Mazes => garden
                .stand(Tile::Hedge, (3, 0), (1, 2))
                .stand(Tile::Water, (4, 2), (2, 2))
                .snake(Player::Leaf, &[(0, 3), (2, 3)]),
            Lesson::Two => garden
                .snake(Player::Leaf, &[(0, 1), (2, 1)])
                .snake(Player::River, &[(5, 3), (3, 3)]),
        }
    })
}

/// A cell of a lesson's picture.
const LESSON_CELL: f64 = 17.0;
