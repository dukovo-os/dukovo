// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The field and the sizes of what is in it, in units, and places in it.

use serde::{Deserialize, Serialize};

use crate::walls::{Cell, ROWS};

/// A unit of the field, in what places are told in.
pub const UNIT: i32 = 1 << 16;
/// The field from side to side.
pub const WIDTH: i32 = 800;
/// The field from the top to the ground.
pub const HEIGHT: i32 = 600;
/// A brick from side to side.
pub const BRICK_WIDTH: i32 = 50;
/// A brick from top to bottom.
pub const BRICK_HEIGHT: i32 = 24;
/// The gap between the top of the field and the wall's top row.
pub const WALL_TOP: i32 = 30;
/// A ball from its middle to its edge.
pub const BALL: i32 = 8;
/// The top of the paddle.
pub const PADDLE_TOP: i32 = 556;
/// The paddle from top to bottom.
pub const PADDLE_HEIGHT: i32 = 14;
/// A capsule from side to side.
pub const CAPSULE_WIDTH: i32 = 38;
/// A capsule from top to bottom.
pub const CAPSULE_HEIGHT: i32 = 22;

/// How high the middle of a ball is that lies on the paddle.
pub(super) const ON_PADDLE: i32 = (PADDLE_TOP - BALL) * UNIT;

// The lowest row leaves a ball room over the paddle.
const _: () =
    assert!(WALL_TOP + ROWS as i32 * BRICK_HEIGHT + 4 * BALL < PADDLE_TOP, "the wall is too high");

/// A place in the field, in [`UNIT`]s from its top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    /// To the right.
    pub x: i32,
    /// Down.
    pub y: i32,
}

/// The left and the top of the brick at `cell`, in units.
#[must_use]
pub fn corner(cell: Cell) -> (i32, i32) {
    (i32::from(cell.column) * BRICK_WIDTH, WALL_TOP + i32::from(cell.row) * BRICK_HEIGHT)
}

/// The middle of the brick at `cell`.
#[must_use]
pub fn middle(cell: Cell) -> Point {
    let (left, top) = corner(cell);
    Point { x: (left + BRICK_WIDTH / 2) * UNIT, y: (top + BRICK_HEIGHT / 2) * UNIT }
}
