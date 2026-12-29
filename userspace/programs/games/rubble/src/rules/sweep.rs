// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a ball meets first on its way, worked out exactly.
//!
//! A ball is a square as large as it is across, so its middle is a point that
//! keeps out of every brick made larger by [`BALL`] all round. The time to
//! each face is a fraction of whole numbers, and fractions are compared by
//! their products, so the first face is the first however near the next is.
//!
//! At a face the ball stands exactly on it. Its other coordinate is rounded
//! back toward where the ball came from, by under a 65,536th of a unit, and
//! as every face lies on a whole unit, that can't take it into a brick it
//! was not already in the way of. So a ball is never inside a brick, and none
//! slips through a corner or between two bricks that touch.

use std::cmp::Ordering;

use super::ball::Paddle;
use super::bricks::Bricks;
use super::field::{
    BALL, BRICK_HEIGHT, BRICK_WIDTH, HEIGHT, ON_PADDLE, PADDLE_HEIGHT, Point, UNIT, WALL_TOP,
    WIDTH, corner,
};
use crate::walls::{COLUMNS, Cell, ROWS};

/// The places the middle of a ball can have between the sides.
const SIDES: (i32, i32) = (BALL * UNIT, (WIDTH - BALL) * UNIT);
/// The highest and the lowest it can have.
const TOP: i32 = BALL * UNIT;
const GROUND: i32 = (HEIGHT - BALL) * UNIT;

/// What a ball can meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Met {
    Brick(Cell),
    Side,
    Top,
    Ground,
    Paddle,
}

/// Where a ball meets something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Meeting {
    pub(super) what: Met,
    /// The ball's middle.
    pub(super) at: Point,
    /// Whether the face stands upright, as the sides do.
    pub(super) upright: bool,
    /// How much of the length to go is left.
    pub(super) left: i32,
}

/// All that a ball can meet.
#[derive(Clone, Copy)]
pub(super) struct Obstacles<'a> {
    pub(super) bricks: &'a Bricks,
    /// The paddle, where it counts.
    pub(super) paddle: Option<&'a Paddle>,
    /// Whether the ground is solid.
    pub(super) ground: bool,
}

/// A face on the way: the share of the way until there is `time` of `of`.
#[derive(Clone, Copy)]
struct Contact {
    what: Met,
    upright: bool,
    time: i64,
    of: i64,
    /// How far the ball's middle is beside the face, for a face it meets with
    /// its edge alone.
    beside: i64,
    /// Whether it meets the very corner, where a neighbor's face goes before.
    corner: bool,
}

impl Contact {
    fn plane(what: Met, upright: bool, far: i32, by: i32) -> Contact {
        let (time, of) = (i64::from(far.max(0)), i64::from(by.abs()));
        Contact { what, upright, time, of, beside: 0, corner: false }
    }

    fn compare(&self, other: &Contact) -> Ordering {
        (self.time * other.of)
            .cmp(&(other.time * self.of))
            .then(self.corner.cmp(&other.corner))
            .then(self.beside.cmp(&other.beside))
    }
}

/// The first thing a ball at `from` meets when it goes `by` right and down,
/// which is `length` long; none if its way is free. A ball that touches a
/// face and goes into it meets it at once, and one that goes along it or away
/// doesn't.
pub(super) fn first(
    from: Point,
    by: (i32, i32),
    length: i32,
    obstacles: Obstacles<'_>,
) -> Option<Meeting> {
    let planes = planes(from, by, obstacles);
    let contact = planes
        .into_iter()
        .flatten()
        .chain(bricks(from, by, obstacles.bricks))
        .min_by(Contact::compare)?;
    // Under the whole way, so each part keeps its sign and fits.
    let part = |whole: i32| (i64::from(whole) * contact.time / contact.of) as i32;
    let whole = |way: i32| contact.time as i32 * way.signum();
    let at = if contact.upright {
        Point { x: from.x + whole(by.0), y: from.y + part(by.1) }
    } else {
        Point { x: from.x + part(by.0), y: from.y + whole(by.1) }
    };
    Some(Meeting { what: contact.what, at, upright: contact.upright, left: length - part(length) })
}

/// What a ball meets of the field's edges and the paddle.
fn planes(from: Point, by: (i32, i32), obstacles: Obstacles<'_>) -> [Option<Contact>; 4] {
    let (dx, dy) = by;
    let side = match dx.signum() {
        1 => Some(SIDES.1 - from.x),
        -1 => Some(from.x - SIDES.0),
        _ => None,
    };
    let side = side.filter(|&far| far < dx.abs());
    let top = Some(from.y - TOP).filter(|&far| dy < 0 && far < -dy);
    let ground = Some(GROUND - from.y).filter(|&far| obstacles.ground && dy > 0 && far < dy);
    [
        side.map(|far| Contact::plane(Met::Side, true, far, dx)),
        top.map(|far| Contact::plane(Met::Top, false, far, dy)),
        ground.map(|far| Contact::plane(Met::Ground, false, far, dy)),
        obstacles.paddle.and_then(|paddle| meets_paddle(from, by, paddle)),
    ]
}

/// The paddle, for a ball that comes down on it or that it was pushed under.
fn meets_paddle(from: Point, (dx, dy): (i32, i32), paddle: &Paddle) -> Option<Contact> {
    let far = ON_PADDLE - from.y;
    let pushed_under = -(BALL + PADDLE_HEIGHT / 2) * UNIT;
    if dy <= 0 || far >= dy || far < pushed_under {
        return None;
    }
    let far = far.max(0);
    let x = i64::from(from.x) + i64::from(dx) * i64::from(far) / i64::from(dy);
    let reach = paddle.half() + BALL * UNIT;
    let beside = (x - i64::from(paddle.at)).abs();
    (beside <= i64::from(reach)).then(|| Contact::plane(Met::Paddle, false, far, dy))
}

/// The bricks a ball meets.
fn bricks(from: Point, by: (i32, i32), bricks: &Bricks) -> impl Iterator<Item = Contact> {
    // The columns or rows that the ball touches or sweeps over.
    let cells = |from: i32, by: i32, size: i32, count: u8| {
        let cell = |place: i32| place.div_euclid(size * UNIT);
        let low = cell(from.min(from + by) - BALL * UNIT);
        let high = cell(from.max(from + by) + BALL * UNIT);
        let count = i32::from(count);
        (low.clamp(0, count) as u8, (high + 1).clamp(0, count) as u8)
    };
    let (left, right) = cells(from.x, by.0, BRICK_WIDTH, COLUMNS);
    let (upper, lower) = cells(from.y - WALL_TOP * UNIT, by.1, BRICK_HEIGHT, ROWS);
    (upper..lower)
        .flat_map(move |row| (left..right).map(move |column| Cell { column, row }))
        .filter(|&cell| bricks.at(cell).is_some())
        .filter_map(move |cell| meets_brick(from, by, cell))
}

/// When something at `at` that goes `by` is between `low` and `high`: after
/// the first of the two lengths and until the second, of `by.abs()`. What
/// doesn't move is there all the time or never.
fn between(at: i32, by: i32, low: i32, high: i32) -> Option<(i64, i64, i64)> {
    let (enters, leaves) = match by.signum() {
        1 => (low - at, high - at),
        -1 => (at - high, at - low),
        _ if low < at && at < high => return Some((-1, 2, 1)),
        _ => return None,
    };
    (leaves > 0).then(|| (i64::from(enters), i64::from(leaves), i64::from(by.abs())))
}

/// The face at which a ball gets into the brick at `cell`, if it does.
fn meets_brick(from: Point, (dx, dy): (i32, i32), cell: Cell) -> Option<Contact> {
    let (left, top) = corner(cell);
    let (right, bottom) = (left + BRICK_WIDTH, top + BRICK_HEIGHT);
    let larger = |low: i32, high: i32| ((low - BALL) * UNIT, (high + BALL) * UNIT);
    let (low_x, high_x) = larger(left, right);
    let (low_y, high_y) = larger(top, bottom);
    let (in_x, out_x, of_x) = between(from.x, dx, low_x, high_x)?;
    let (in_y, out_y, of_y) = between(from.y, dy, low_y, high_y)?;
    let later = (in_x * of_y).cmp(&(in_y * of_x));
    let (time, of) = if later.is_gt() { (in_x, of_x) } else { (in_y, of_y) };
    let gets_in = (0..of).contains(&time) && time * of_x < out_x * of && time * of_y < out_y * of;
    if !gets_in {
        return None;
    }
    let beside = |from: i32, by: i32, low: i32, high: i32| {
        let along = i64::from(from) + i64::from(by) * time / of;
        (i64::from(low * UNIT) - along).max(along - i64::from(high * UNIT)).max(0)
    };
    Some(Contact {
        what: Met::Brick(cell),
        upright: later.is_gt(),
        time,
        of,
        beside: if later.is_gt() {
            beside(from.y, dy, top, bottom)
        } else {
            beside(from.x, dx, left, right)
        },
        corner: later.is_eq(),
    })
}
