// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How loose bricks look on their way down.
//!
//! The rules let a piece of the wall fall as one. On the screen each of its
//! bricks turns by itself and drifts away from its neighbors, more the
//! farther it has fallen, with dust behind. All of it follows from the number
//! of the fall, the cell a brick is from and how far down it is, so the same
//! game shows the same fall again, and a brick bursts where it is seen.

use dukui::layout::{Point, Vector};

use crate::draw::{Cloud, Dice, Loose, length, middle_of, placed};
use crate::rules::Brick;
use crate::rules::field::{HEIGHT, middle};
use crate::rules::seen::Fall;
use crate::walls::Cell;

/// How much faster a fall gets, in lengths a second squared, as the rules
/// have it.
const GRAVITY: f64 = 900.0;
/// How fast a brick turns at least and how much faster at most, in radians a
/// second, and how fast it drifts aside at most, in lengths a second.
const TURNS: (f64, f64) = (0.4, 2.4);
const DRIFTS: f64 = 34.0;
/// How far a brick is behind the others in the middle of a fall at most.
const LAGS: f64 = 9.0;
/// How far a brick falls before the dust behind it is as strong as it gets.
const RAISES: f64 = 46.0;
/// How long the dust of a fall is seen, and how long it is at its strongest.
const DUST: (f64, f64) = (0.9, 0.4);

/// How long something falls that is `down` under where it was.
pub(super) fn time_of(down: f64) -> f64 {
    (2.0 * down.max(0.0) / GRAVITY).sqrt()
}

/// How far what falls for `time` is down.
fn down_after(time: f64) -> f64 {
    GRAVITY / 2.0 * time * time
}

/// The brick of `fall` that is from `cell`, `down` under it. Calm has it fall
/// straight.
pub(super) fn tumbled(fall: u32, (cell, brick): (Cell, Brick), down: f64, calm: bool) -> Loose {
    let from = placed(middle(cell)) + Vector::new(0.0, down);
    if calm {
        return Loose { cell, brick, at: from, turn: 0.0, dust: 0.0 };
    }
    let mut dice = Dice::new(u64::from(fall) << 16 | cell.index() as u64);
    let time = time_of(down);
    let (least, more) = TURNS;
    let side = if dice.below(2) == 0 { 1.0 } else { -1.0 };
    let turn = side * (least + more * dice.part()) * time;
    let aside = (dice.part() * 2.0 - 1.0) * DRIFTS * time;
    // It is with the others again when it lands, as it bursts with them.
    let lag = dice.part() * LAGS * 4.0 * (time * (1.0 - time)).max(0.0);
    let at = from + Vector::new(aside, -lag);
    Loose { cell, brick, at, turn, dust: (down / RAISES).min(1.0) as f32 }
}

/// The bricks of `fall`, `part` of the way from the last step to the next.
pub(super) fn on_the_way(fall: &Fall, part: f64, calm: bool) -> impl Iterator<Item = Loose> {
    let (was, now) = (length(fall.was), length(fall.down));
    let down = was + (now - was) * part;
    fall.bricks.iter().map(move |&brick| tumbled(fall.number, brick, down, calm))
}

/// The bricks that were in the falls `before` a step and in none `after` it:
/// they burst, each where it was seen last.
pub(super) fn landed<'a>(
    before: &'a [Fall],
    after: &'a [Fall],
) -> impl Iterator<Item = (Brick, Point)> + 'a {
    before.iter().flat_map(move |fall| {
        let left = after.iter().find(|one| one.number == fall.number);
        let is_there = move |cell: Cell| {
            left.is_some_and(|left| left.bricks.iter().any(|(one, _)| *one == cell))
        };
        let gone = fall.bricks.iter().filter(move |(cell, _)| !is_there(*cell));
        gone.map(|&(cell, brick)| {
            let Loose { at, .. } = tumbled(fall.number, (cell, brick), length(fall.down), false);
            // On the ground, or on the paddle over it.
            (brick, Point::new(at.x, at.y.min(f64::from(HEIGHT) - 8.0)))
        })
    })
}

/// The dust that a piece of the wall leaves where it came loose and takes
/// down with it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Dust {
    /// The middle of the piece while it still stood.
    from: Point,
    size: f64,
}

impl Dust {
    pub(super) fn of(fall: &Fall) -> Dust {
        // The cloud of seven bricks is 54 lengths large; one brick or thirty
        // are held to what still looks like dust.
        let size = 54.0 * (fall.bricks.len() as f64 / 7.0).sqrt();
        Dust { from: middle_of(&fall.bricks), size: size.clamp(24.0, 84.0) }
    }

    /// Whether it is gone `time` after the piece came loose.
    pub(super) fn is_gone(time: f64) -> bool {
        time >= DUST.0
    }

    /// What is seen of it `time` after the piece came loose.
    pub(super) fn clouds(self, time: f64) -> [Cloud; 2] {
        let (lasts, strongest) = DUST;
        let coming = time / 0.1;
        let going = (lasts - time) / (lasts - strongest);
        let faded = coming.min(going).clamp(0.0, 1.0) as f32;
        let down = down_after(time);
        let cloud = |aside: f64, part: f64, size: f64| {
            let at = self.from + Vector::new(aside * self.size, part * down);
            let at = Point::new(at.x, at.y.min(f64::from(HEIGHT) - 10.0));
            Cloud { at, size: self.size * size * (0.8 + 0.5 * time), faded }
        };
        [cloud(-0.2, 0.3, 1.0), cloud(0.3, 0.95, 0.74)]
    }
}
