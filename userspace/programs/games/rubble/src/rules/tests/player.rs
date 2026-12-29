// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A simple player: it keeps the paddle under the lowest ball that comes
//! down, takes each with another part of it, and looks at no brick.

use dukui::Random;

use crate::rules::ball::Ball;
use crate::rules::field::{BALL, UNIT, WIDTH};
use crate::rules::game::STEPS;
use crate::rules::{Game, Input};

/// How fast it moves the paddle, which is as fast as the keys do.
const FASTEST: i32 = 900 * UNIT / STEPS as i32;

pub(crate) struct Player {
    whim: Random,
    /// It lets one ball in so many go by; none at 0.
    misses: u32,
    /// The ball it goes for, and how far beside its middle it wants to meet
    /// it.
    after: Option<u32>,
    beside: i32,
    /// The steps it has yet to wait before it sends a ball, and from where.
    waits: u32,
    from: i32,
}

impl Player {
    pub(crate) fn new(seed: u64, misses: u32) -> Player {
        let whim = Random::from_seed(!seed);
        Player { whim, misses, after: None, beside: 0, waits: 0, from: WIDTH / 2 * UNIT }
    }

    /// A number from `-most` to `most`.
    fn about(&mut self, most: i32) -> i32 {
        self.whim.below(2 * most as u32 + 1) as i32 - most
    }

    /// Chooses with which part of the paddle to meet the next ball.
    fn choose(&mut self, half: i32) {
        let reach = half / UNIT;
        self.beside = if self.misses > 0 && self.whim.below(self.misses) == 0 {
            // As near as it can be and yet miss the ball.
            (reach + BALL + 20) * [-1, 1][self.whim.below(2) as usize]
        } else {
            self.about(reach * 8 / 10)
        } * UNIT;
    }

    /// What it does in the next step of `game`.
    pub(crate) fn plays(&mut self, game: &Game) -> Input {
        let paddle = game.paddle.at;
        let half = game.paddle.half();
        let down = |ball: &&Ball| ball.rest.is_none() && !ball.way.goes_up();
        let lowest = game.balls.iter().filter(down).max_by_key(|ball| ball.at.y);
        if let Some(ball) = lowest {
            if self.after != Some(ball.number) {
                self.after = Some(ball.number);
                self.choose(half);
            }
            return self.goes_to(ball.at.x - self.beside, paddle);
        }
        self.after = None;
        if game.balls.iter().all(|ball| ball.rest.is_none()) {
            return Input::default();
        }
        if self.waits == 0 {
            self.waits = STEPS / 2;
            self.from = (WIDTH / 2 + self.about(WIDTH / 3)) * UNIT;
        }
        self.waits -= 1;
        Input { send: self.waits == 0, ..self.goes_to(self.from, paddle) }
    }

    fn goes_to(&self, place: i32, paddle: i32) -> Input {
        let place = paddle + (place - paddle).clamp(-FASTEST, FASTEST);
        Input { place: Some(place), ..Input::default() }
    }
}
