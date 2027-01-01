// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bricks that came loose and fall as one piece.

use serde::{Deserialize, Serialize};

use super::ball::Paddle;
use super::bricks::Brick;
use super::field::{BRICK_HEIGHT, BRICK_WIDTH, HEIGHT, Point, UNIT, middle};
use super::game::{Floor, STEPS};
use crate::walls::Cell;

/// What a step adds to how far a fall goes in a step: 900 units a second
/// squared.
const FASTER: i32 = 900 * UNIT / (STEPS * STEPS) as i32;

/// The points of `bricks` that fall together.
pub(crate) fn points(bricks: usize) -> u32 {
    let each = match bricks {
        0..5 => 20,
        5..10 => 40,
        _ => 60,
    };
    each * bricks as u32
}

/// A piece of a wall that falls.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Fall {
    /// Tells it from the others for as long as it is there.
    pub(super) number: u32,
    /// Its bricks and the cells they fell from.
    pub(super) bricks: Vec<(Cell, Brick)>,
    /// How far down it is before the last step and after it.
    pub(super) was: i32,
    pub(super) down: i32,
    speed: i32,
}

impl Fall {
    pub(super) fn new(number: u32, bricks: Vec<(Cell, Brick)>) -> Fall {
        Fall { number, bricks, was: 0, down: 0, speed: 0 }
    }

    /// The middle of the brick that fell from `cell`.
    fn place(&self, cell: Cell) -> Point {
        let from = middle(cell);
        Point { y: from.y + self.down, ..from }
    }

    /// Lets it fall for a step, and answers which bricks burst, where and on
    /// what.
    pub(super) fn fall(&mut self, paddle: &Paddle) -> Vec<(Brick, Point, Floor)> {
        self.speed += FASTER;
        self.down += self.speed;
        let half = BRICK_HEIGHT / 2 * UNIT;
        let mut burst = Vec::new();
        for (cell, brick) in std::mem::take(&mut self.bricks) {
            let at = self.place(cell);
            let (top, bottom) = (at.y - half, at.y + half);
            if paddle.touches(at.x, BRICK_WIDTH / 2, top, bottom) {
                burst.push((brick, at, Floor::Paddle));
            } else if bottom >= HEIGHT * UNIT {
                burst.push((brick, at, Floor::Ground));
            } else {
                self.bricks.push((cell, brick));
            }
        }
        burst
    }

    /// Whether it is one: a kept game may have been edited.
    pub(super) fn is_sound(&self) -> bool {
        let down = 0..=HEIGHT * UNIT;
        !self.bricks.is_empty()
            && self.bricks.iter().all(|(cell, brick)| cell.is_in_wall() && brick.material.breaks())
            && down.contains(&self.was)
            && down.contains(&self.down)
            && (0..=HEIGHT * UNIT).contains(&self.speed)
    }
}
