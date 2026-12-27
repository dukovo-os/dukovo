// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Seen`]: all a person may see of a game now. The painter, the words for a
//! screen reader and an AI client get this and nothing else.
//!
//! What moves has its place before the last step and after it, so that a
//! frame between two steps can draw it between them. Places are in
//! [`super::field::UNIT`]s.

use super::capsule::Lasting;
use super::{Brick, Game, Point, Power, STEPS, Status, Way};
use crate::walls::{Cell, Cells, Material, Place};

/// A ball as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ball {
    /// Tells it from the others for as long as it is there.
    pub number: u32,
    /// Its middle before the last step.
    pub was: Point,
    /// Its middle now.
    pub at: Point,
    /// The way it flies.
    pub way: Way,
    /// Whether it lies on the paddle.
    pub rests: bool,
}

/// The paddle as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paddle {
    /// Its middle before the last step.
    pub was: i32,
    /// Its middle now.
    pub at: i32,
    /// How wide it is.
    pub width: i32,
}

/// A capsule as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capsule {
    /// Tells it from the others for as long as it is there.
    pub number: u32,
    /// What is in it.
    pub power: Power,
    /// Its middle before the last step.
    pub was: Point,
    /// Its middle now.
    pub at: Point,
}

/// A piece of the wall that falls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fall {
    /// Tells it from the others for as long as it is there, and gives the
    /// drawing something to choose how it turns by.
    pub number: u32,
    /// Its bricks that have not burst, and the cells they fell from.
    pub bricks: Vec<(Cell, Brick)>,
    /// How far under those cells it was before the last step.
    pub was: i32,
    /// How far under them it is now.
    pub down: i32,
}

/// A power that lasts for a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lasts {
    /// Which.
    pub power: Power,
    /// The milliseconds left.
    pub left_ms: u32,
    /// The milliseconds it lasts in all.
    pub of_ms: u32,
}

/// What a person may see of a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The wall's name.
    pub name: String,
    /// The scene.
    pub place: Place,
    /// The level's number in the journey; none for a person's own wall.
    pub level: Option<u8>,
    /// The bricks that stand, row by row; none for a cell with none.
    pub bricks: Vec<Option<Brick>>,
    /// How many of them a ball can break. The wall is cleared at 0.
    pub left: u32,
    /// The bricks of this wall that broke or burst, whose rubble lies on the
    /// ground, row by row.
    pub gone: Vec<(Cell, Material)>,
    /// The balls, 9 at most.
    pub balls: Vec<Ball>,
    /// The paddle.
    pub paddle: Paddle,
    /// The capsules that fall, 2 at most.
    pub capsules: Vec<Capsule>,
    /// What came loose and has not burst.
    pub falls: Vec<Fall>,
    /// The powers that last for a time, which are on now.
    pub powers: Vec<Lasts>,
    /// Where the game stands.
    pub status: Status,
    /// The points.
    pub score: u32,
    /// Those of them that the wall at hand brought.
    pub score_here: u32,
    /// The lives, with the one that is played.
    pub lives: u8,
    /// The bricks that balls broke in this game.
    pub broken: u32,
    /// The bricks that fell in this game.
    pub fallen: u32,
    /// The most bricks that fell at once out of the wall at hand.
    pub largest_fall: u32,
    /// The time in which a ball flew, in milliseconds.
    pub played_ms: u64,
    /// Whether the game was ever played with help.
    pub helped: bool,
}

/// The milliseconds of `steps`.
fn ms(steps: u32) -> u64 {
    u64::from(steps) * 1000 / u64::from(STEPS)
}

impl Game {
    /// The bricks of the wall that neither stand nor fall.
    fn gone(&self) -> Vec<(Cell, Material)> {
        let falling: Cells =
            self.falls.iter().flat_map(|fall| &fall.bricks).map(|(cell, _)| *cell).collect();
        let is_gone = |cell: Cell| self.bricks.at(cell).is_none() && !falling.contains(cell);
        self.wall.bricks().filter(|&(cell, _)| is_gone(cell)).collect()
    }

    /// What a person may see now.
    #[must_use]
    pub fn seen(&self) -> Seen {
        let powers = Lasting::POWERS.into_iter().filter(|&power| self.lasting.has(power));
        let paddle = &self.paddle;
        Seen {
            name: self.wall.name().to_owned(),
            place: self.wall.place(),
            level: (self.level > 0).then_some(self.level),
            bricks: self.bricks.cells().to_vec(),
            left: self.bricks.left() as u32,
            gone: self.gone(),
            balls: self
                .balls
                .iter()
                .map(|ball| Ball {
                    number: ball.number,
                    was: ball.was,
                    at: ball.at,
                    way: ball.way,
                    rests: ball.rest.is_some(),
                })
                .collect(),
            paddle: Paddle { was: paddle.was, at: paddle.at, width: paddle.half() * 2 },
            capsules: self
                .capsules
                .iter()
                .map(|capsule| Capsule {
                    number: capsule.number,
                    power: capsule.power,
                    was: capsule.was,
                    at: capsule.at,
                })
                .collect(),
            falls: self
                .falls
                .iter()
                .map(|fall| Fall {
                    number: fall.number,
                    bricks: fall.bricks.clone(),
                    was: fall.was,
                    down: fall.down,
                })
                .collect(),
            powers: powers
                .map(|power| Lasts {
                    power,
                    left_ms: ms(self.lasting.left(power)) as u32,
                    of_ms: ms(power.steps().unwrap_or(0)) as u32,
                })
                .collect(),
            status: self.status(),
            score: self.score,
            score_here: self.score - self.score_before,
            lives: self.lives,
            broken: self.broken,
            fallen: self.fallen,
            largest_fall: self.largest_fall,
            played_ms: ms(self.played),
            helped: self.helped,
        }
    }
}
