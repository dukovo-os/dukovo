// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A ball, and the paddle that sends it back.

use serde::{Deserialize, Serialize};

use super::field::{BALL, HEIGHT, ON_PADDLE, PADDLE_HEIGHT, PADDLE_TOP, Point, UNIT, WIDTH};
use super::game::{Input, STEPS};
use super::way::{DEGREE, Way};

/// The most balls at once.
pub(super) const MOST_BALLS: usize = 9;
/// The way off upright a ball takes at the paddle's end.
const MOST_ASIDE: i32 = 60 * DEGREE;
/// The way off upright of a new ball.
const LEAN: i32 = 15 * DEGREE;

/// Half the paddle, in units, with help and without.
const HALF: i32 = 50;
const HALF_WITH_HELP: i32 = 75;
/// How fast the keys move the paddle at last, in units a second, also with
/// Shift held.
const FASTEST: i32 = 900 * UNIT / STEPS as i32;
const FASTEST_IN_SMALL_STEPS: i32 = FASTEST / 5;
/// What a step adds to that: it is there in an eighth of a second.
const FASTER: i32 = FASTEST / (STEPS as i32 / 8);

/// A ball.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Ball {
    /// Tells it from the others for as long as it is there.
    pub(super) number: u32,
    /// Its middle before the last step and after it.
    pub(super) was: Point,
    pub(super) at: Point,
    pub(super) way: Way,
    /// Where it lies on the paddle, if it does.
    pub(super) rest: Option<Rest>,
    /// The steps since it touched the paddle or a brick that breaks.
    pub(super) astray: u32,
    /// Whether the turns that take it out of a circle make its way flatter.
    pub(super) flattens: bool,
}

/// How a ball lies on the paddle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Rest {
    /// In the middle, as a new one.
    New,
    /// This far right of the middle, where Catch holds it.
    Held(i32),
}

impl Ball {
    pub(super) fn new(number: u32, paddle: &Paddle) -> Ball {
        let at = paddle.resting(Rest::New);
        Ball {
            number,
            was: at,
            at,
            way: Way::up(0),
            rest: Some(Rest::New),
            astray: 0,
            flattens: true,
        }
    }

    /// Whether it is inside the field: a kept game may have been edited.
    pub(super) fn is_in_field(&self) -> bool {
        let across = BALL * UNIT..=(WIDTH - BALL) * UNIT;
        let within = |at: Point| {
            across.contains(&at.x) && (BALL * UNIT..=(HEIGHT + BALL) * UNIT).contains(&at.y)
        };
        within(self.was) && within(self.at)
    }
}

/// The paddle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Paddle {
    /// Its middle before the last step and after it.
    pub(super) was: i32,
    pub(super) at: i32,
    /// Whether help and Wide make it wider.
    pub(super) helped: bool,
    pub(super) wide: bool,
    /// How far the keys move it in a step, to the right.
    speed: i32,
    /// Whether it moved to the left last.
    came_left: bool,
}

impl Paddle {
    pub(super) fn new(helped: bool) -> Paddle {
        let at = WIDTH / 2 * UNIT;
        Paddle { was: at, at, helped, wide: false, speed: 0, came_left: false }
    }

    /// Half its width.
    pub(super) fn half(&self) -> i32 {
        let half = if self.helped { HALF_WITH_HELP } else { HALF } * UNIT;
        if self.wide { half / 2 * 3 } else { half }
    }

    /// Moves it for a step.
    pub(super) fn go(&mut self, input: Input) {
        let toward = i32::from(input.right) - i32::from(input.left);
        let fastest = if input.slow { FASTEST_IN_SMALL_STEPS } else { FASTEST };
        // A key let go stops it, and the other way starts from a stand.
        let speed = if toward == self.speed.signum() { self.speed } else { 0 };
        self.speed = (speed + toward * FASTER).clamp(-fastest, fastest);
        let place = input.place.map_or(self.at, |place| place.clamp(0, WIDTH * UNIT));
        self.at = self.within(place + self.speed);
        if self.at != self.was {
            self.came_left = self.at < self.was;
        }
    }

    /// Keeps it in the field, which a wider one may leave.
    pub(super) fn stay(&mut self) {
        self.at = self.within(self.at);
    }

    fn within(&self, place: i32) -> i32 {
        place.clamp(self.half(), WIDTH * UNIT - self.half())
    }

    /// Where a ball that touches it at `at` lies on it.
    pub(super) fn hold(&self, at: Point) -> Rest {
        Rest::Held((at.x - self.at).clamp(-self.half(), self.half()))
    }

    /// The middle of a ball that lies on it.
    pub(super) fn resting(&self, rest: Rest) -> Point {
        let x = self.at
            + match rest {
                Rest::New => 0,
                Rest::Held(aside) => aside.clamp(-self.half(), self.half()),
            };
        Point { x: x.clamp(BALL * UNIT, (WIDTH - BALL) * UNIT), y: ON_PADDLE }
    }

    /// The way a ball takes that touches it at `at`: upright from the middle,
    /// flatter toward the ends.
    pub(super) fn sends(&self, at: Point) -> Way {
        let aside = i64::from(at.x - self.at) * i64::from(MOST_ASIDE);
        let tenths = (aside / i64::from(self.half())) as i32;
        Way::up(tenths.clamp(-MOST_ASIDE, MOST_ASIDE))
    }

    /// The way a new ball takes.
    pub(super) fn sends_new(&self) -> Way {
        Way::up(if self.came_left { -LEAN } else { LEAN })
    }

    /// Whether something from side to side `half` about `x`, between the
    /// heights `top` and `bottom`, touches it.
    pub(super) fn touches(&self, x: i32, half: i32, top: i32, bottom: i32) -> bool {
        let beside = (x - self.at).abs() < self.half() + half * UNIT;
        beside && bottom >= PADDLE_TOP * UNIT && top <= (PADDLE_TOP + PADDLE_HEIGHT) * UNIT
    }

    /// Whether it is a paddle: a kept game may have been edited.
    pub(super) fn is_sound(&self) -> bool {
        let across = 0..=WIDTH * UNIT;
        across.contains(&self.was)
            && across.contains(&self.at)
            && self.at == self.within(self.at)
            && self.speed.abs() <= FASTEST
    }
}
