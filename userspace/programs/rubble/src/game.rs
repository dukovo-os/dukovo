// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of Rubble Rebound: launch, speed, lives, score, capsules and
//! their effects, clearing a level and losing the game.
//!
//! [`Game`] owns a [`Field`](crate::physics::Field) and moves it one step
//! of [`STEPS_PER_SECOND`] at a time. [`Game::step`] returns what happened
//! as [`Event`]s, so the window can tell the screen reader and, later,
//! play a sound for each. Everything that decides a bounce or a drop uses
//! whole numbers and the game's seeded random numbers, so a seed replays
//! a game exactly. When a rule seems wrong, the tests at the bottom of
//! this file say what each one is, and `physics.rs` holds the motion.

use std::num::NonZeroU32;

use game_kit::random::Random;
use serde::{Deserialize, Serialize};

use crate::levels::{self, Level};
use crate::physics::{
    BRICK_HEIGHT, BRICK_WIDTH, Ball, Falling, Field, PADDLE_WIDE_WIDTH, PADDLE_WIDTH, Power,
    STEPS_PER_SECOND, Touch, UNIT, WALL_TOP,
};

/// How many lives a game starts with.
pub const START_LIVES: u32 = 3;
/// The most lives a player holds.
pub const MOST_LIVES: u32 = 5;
/// The score at which each extra life comes.
pub const EXTRA_LIFE_EVERY: u32 = 10_000;
/// The points for each hit on a brick that can break.
pub const POINTS_PER_HIT: u32 = 10;
/// The points for each capsule caught.
pub const POINTS_PER_CAPSULE: u32 = 50;
/// The points, for each life left, for clearing the last level.
pub const POINTS_PER_LIFE_LEFT: u32 = 50;
/// Paddle hits between one rise in the ball's speed and the next.
pub const HITS_PER_SPEED_STEP: u32 = 8;
/// How much of 100 more the ball's speed grows by each step.
const SPEED_STEP_PERCENT: i64 = 104;
/// The most capsules falling at once.
pub const MOST_FALLING: usize = 2;
/// The most balls in play.
pub const MOST_BALLS: usize = 9;
/// The chance of a capsule from a brick that breaks is 1 in this.
const DROP_ONE_IN: u32 = 7;
/// The angle in degrees a Triple capsule splits a ball by.
const SPLIT_ANGLE: i32 = 30;
/// How long a Wide capsule works, in steps.
const WIDE_STEPS: u32 = 20 * STEPS_PER_SECOND;
/// How long an Easy capsule works, in steps.
const EASY_STEPS: u32 = 15 * STEPS_PER_SECOND;
/// How long a Catch capsule works, in steps.
const CATCH_STEPS: u32 = 20 * STEPS_PER_SECOND;
/// How much of 100 of its speed the ball keeps while Easy works.
const EASY_PERCENT: i64 = 70;
/// The keyboard paddle's top speed in units a second, and how long it
/// takes to reach it in steps.
const KEY_SPEED: i64 = 900;
const KEY_RAMP_STEPS: i64 = STEPS_PER_SECOND as i64 / 8;
/// How much slower the paddle moves while Shift is held.
const SLOW_DIVISOR: i32 = 3;

/// How fast the ball starts, as the menu offers it.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    /// 300 units a second at the start.
    Relaxed,
    /// 380 units a second at the start.
    #[default]
    Normal,
    /// 460 units a second at the start.
    Fast,
}

impl Speed {
    /// The three speeds, slowest first.
    pub const ALL: [Speed; 3] = [Speed::Relaxed, Speed::Normal, Speed::Fast];

    /// The ball's speed at the start of a life, in units a second.
    pub fn start(self) -> i64 {
        match self {
            Speed::Relaxed => 300,
            Speed::Normal => 380,
            Speed::Fast => 460,
        }
    }

    /// The name the menu and the reader use.
    pub fn name(self) -> &'static str {
        match self {
            Speed::Relaxed => "Relaxed",
            Speed::Normal => "Normal",
            Speed::Fast => "Fast",
        }
    }
}

/// What a game is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// Balls are moving or waiting to be launched.
    Playing,
    /// Every brick that can break is gone.
    Cleared,
    /// The last ball was lost with no life left.
    Over,
}

/// What happened in a step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// A ball hit a brick that did not break yet.
    Hit {
        /// The brick's column.
        column: usize,
        /// The brick's row.
        row: usize,
    },
    /// A ball broke a brick.
    Broke {
        /// The brick's column.
        column: usize,
        /// The brick's row.
        row: usize,
    },
    /// The paddle caught a capsule.
    Caught(Power),
    /// The score reached a multiple of 10,000 and a life came with it.
    ExtraLife,
    /// A ball passed the paddle.
    LostBall,
    /// The last ball in play was lost.
    LostLife {
        /// The lives left, which are 0 when the game is over.
        lives: u32,
    },
    /// The level was cleared.
    Cleared {
        /// The points for clearing it, a life bonus included after the
        /// last level.
        bonus: u32,
        /// Whether it was the last level.
        last: bool,
    },
    /// The game is over.
    Over,
}

/// The keys that move the paddle, as they are held.
#[derive(Clone, Copy, Debug, Default)]
struct Keys {
    left: bool,
    right: bool,
    slow: bool,
}

/// A timed effect: how long it still works and how long it lasts whole.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    /// Steps left.
    pub left: u32,
    /// Steps the effect lasts in all.
    pub total: u32,
}

/// One game, from the first level a player chose to the end.
#[derive(Clone, Debug)]
pub struct Game {
    field: Field,
    random: Random,
    speed: Speed,
    level: usize,
    score: u32,
    lives: u32,
    next_extra_life: u32,
    paddle_hits: u32,
    /// The ball's speed, in thousandths of a unit a second.
    ball_speed: i64,
    applied_speed: i32,
    wide: u32,
    easy: u32,
    catching: u32,
    keys: Keys,
    key_velocity: i32,
    paddle_target: i32,
    phase: Phase,
}

impl Game {
    /// A game at `speed` that starts at the level numbered `level`
    /// (from 0), with the lives and score a game starts with.
    ///
    /// # Panics
    ///
    /// If there is no such level.
    pub fn new(speed: Speed, level: usize, random: Random) -> Game {
        let mut game = Game {
            field: Field::default(),
            random,
            speed,
            level,
            score: 0,
            lives: START_LIVES,
            next_extra_life: EXTRA_LIFE_EVERY,
            paddle_hits: 0,
            ball_speed: 0,
            applied_speed: 0,
            wide: 0,
            easy: 0,
            catching: 0,
            keys: Keys::default(),
            key_velocity: 0,
            paddle_target: 0,
            phase: Phase::Playing,
        };
        game.begin_level(&levels::all()[level]);
        game
    }

    /// Sets the field up for `level` with a ball on the paddle.
    fn begin_level(&mut self, level: &Level) {
        self.field = Field::new(level.grid());
        self.begin_life();
        self.phase = Phase::Playing;
    }

    /// Puts a ball on the paddle, ends every effect and starts the
    /// ball's speed over.
    fn begin_life(&mut self) {
        self.wide = 0;
        self.easy = 0;
        self.catching = 0;
        self.paddle_hits = 0;
        self.ball_speed = self.speed.start() * 1000;
        self.field.paddle.width = PADDLE_WIDTH;
        self.field.balls.clear();
        self.field.balls.push(Ball::resting(&self.field.paddle, 0));
        self.paddle_target = self.field.paddle.center;
        self.applied_speed = self.step_speed();
    }

    /// The field: its bricks, paddle, balls and capsules.
    pub fn field(&self) -> &Field {
        &self.field
    }

    /// The level being played, from 0.
    pub fn level_index(&self) -> usize {
        self.level
    }

    /// The level being played.
    pub fn level(&self) -> &'static Level {
        &levels::all()[self.level]
    }

    /// Whether the level being played is the last.
    pub fn is_last_level(&self) -> bool {
        self.level + 1 == levels::all().len()
    }

    /// The speed the game was started at.
    pub fn speed(&self) -> Speed {
        self.speed
    }

    /// The score.
    pub fn score(&self) -> u32 {
        self.score
    }

    /// The lives left, the one being played included.
    pub fn lives(&self) -> u32 {
        self.lives
    }

    /// What the game is doing.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether the paddle holds a ball for the player to send on.
    pub fn is_holding_a_ball(&self) -> bool {
        self.field.balls.iter().any(|ball| ball.held.is_some())
    }

    /// Whether a ball is moving, which is when the pointer is held in
    /// the window.
    pub fn has_a_ball_in_play(&self) -> bool {
        self.phase == Phase::Playing && self.field.balls.iter().any(|ball| ball.held.is_none())
    }

    /// How long the effect of `power` still works, if it does. Only the
    /// timed powers, Wide, Easy and Catch, have a timer.
    pub fn timer(&self, power: Power) -> Option<Timer> {
        let (left, total) = match power {
            Power::Wide => (self.wide, WIDE_STEPS),
            Power::Easy => (self.easy, EASY_STEPS),
            Power::Catch => (self.catching, CATCH_STEPS),
            Power::Triple | Power::Life => return None,
        };
        (left > 0).then_some(Timer { left, total })
    }

    /// The ball's speed in units a second, as the menu's table counts it.
    pub fn ball_speed(&self) -> i64 {
        self.ball_speed * self.effect_percent() / 100_000
    }

    fn effect_percent(&self) -> i64 {
        if self.easy > 0 { EASY_PERCENT } else { 100 }
    }

    /// The ball's speed in 256ths of a unit a step.
    fn step_speed(&self) -> i32 {
        let per_step = self.ball_speed * self.effect_percent() / 100 * i64::from(UNIT)
            / (1000 * i64::from(STEPS_PER_SECOND));
        per_step as i32
    }

    /// Sends the balls the paddle holds on their way.
    pub fn launch(&mut self) {
        if self.phase == Phase::Playing {
            self.field.release(self.step_speed());
        }
    }

    /// Sets which paddle keys are held: the left and right keys, and
    /// whether Shift asks for slow, fine moves.
    pub fn set_keys(&mut self, left: bool, right: bool, slow: bool) {
        self.keys = Keys { left, right, slow };
    }

    /// Moves the paddle's middle to `center`, in 256ths of a unit, as a
    /// pointer that is free does.
    pub fn move_paddle_to(&mut self, center: i32) {
        self.paddle_target = self.field.paddle.clamped(center);
    }

    /// Moves the paddle by `by` 256ths of a unit, as the mouse's own
    /// motion does while the pointer is held.
    pub fn move_paddle_by(&mut self, by: i32) {
        self.move_paddle_to(self.paddle_target.saturating_add(by));
    }

    /// Runs one step of the rules and returns what happened. A game that
    /// is cleared or over does nothing.
    pub fn step(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        if self.phase != Phase::Playing {
            return events;
        }
        self.run_timers();
        self.move_paddle_with_keys();
        let speed = self.step_speed();
        if speed != self.applied_speed {
            self.applied_speed = speed;
            self.field.set_speed(speed);
        }
        let mut touches = Vec::new();
        self.field.step(self.paddle_target, self.catching > 0, &mut touches);
        for touch in touches {
            self.apply(touch, &mut events);
        }
        self.settle(&mut events);
        events
    }

    fn run_timers(&mut self) {
        self.wide = self.wide.saturating_sub(1);
        self.easy = self.easy.saturating_sub(1);
        self.catching = self.catching.saturating_sub(1);
        self.field.paddle.width = if self.wide > 0 { PADDLE_WIDE_WIDTH } else { PADDLE_WIDTH };
    }

    /// Ramps the keyboard paddle up to its top speed in an eighth of a
    /// second, and stops it the moment the keys come up.
    fn move_paddle_with_keys(&mut self) {
        let direction = i32::from(self.keys.right) - i32::from(self.keys.left);
        let top = (KEY_SPEED * i64::from(UNIT) / i64::from(STEPS_PER_SECOND)) as i32;
        let top = if self.keys.slow { top / SLOW_DIVISOR } else { top };
        if direction == 0 {
            self.key_velocity = 0;
            return;
        }
        let ramp =
            (KEY_SPEED * i64::from(UNIT) / i64::from(STEPS_PER_SECOND) / KEY_RAMP_STEPS) as i32;
        if self.key_velocity.signum() != direction {
            self.key_velocity = 0;
        }
        self.key_velocity = (self.key_velocity + direction * ramp).clamp(-top, top);
        self.move_paddle_by(self.key_velocity);
    }

    fn apply(&mut self, touch: Touch, events: &mut Vec<Event>) {
        match touch {
            Touch::Brick { column, row, broke, drops } => {
                self.award(POINTS_PER_HIT, events);
                if broke {
                    events.push(Event::Broke { column, row });
                    self.maybe_drop(column, row, drops);
                } else {
                    events.push(Event::Hit { column, row });
                }
            }
            Touch::Paddle | Touch::Held => self.note_paddle_hit(),
            Touch::Caught(power) => {
                self.award(POINTS_PER_CAPSULE, events);
                self.take_effect(power);
                events.push(Event::Caught(power));
            }
            Touch::Lost => events.push(Event::LostBall),
            Touch::Wall | Touch::Steel | Touch::Missed => {}
        }
    }

    /// Counts a paddle hit and speeds the ball up on every eighth.
    fn note_paddle_hit(&mut self) {
        self.paddle_hits += 1;
        if self.paddle_hits.is_multiple_of(HITS_PER_SPEED_STEP) {
            let top = self.speed.start() * 2000;
            self.ball_speed = (self.ball_speed * SPEED_STEP_PERCENT / 100).min(top);
        }
    }

    /// Adds `points` and gives a life for each multiple of
    /// [`EXTRA_LIFE_EVERY`] the score passes.
    fn award(&mut self, points: u32, events: &mut Vec<Event>) {
        self.score += points;
        while self.score >= self.next_extra_life {
            self.next_extra_life += EXTRA_LIFE_EVERY;
            if self.lives < MOST_LIVES {
                self.lives += 1;
                events.push(Event::ExtraLife);
            }
        }
    }

    /// Drops a capsule from the brick that just broke: always from a
    /// capsule brick, otherwise 1 time in 7, and never when
    /// [`MOST_FALLING`] are already falling.
    fn maybe_drop(&mut self, column: usize, row: usize, always: bool) {
        let chance = NonZeroU32::new(DROP_ONE_IN).unwrap_or(NonZeroU32::MIN);
        let lucky = self.random.below(chance) == 0;
        if !(always || lucky) || self.field.falling.len() >= MOST_FALLING {
            return;
        }
        let kinds = NonZeroU32::new(Power::ALL.len() as u32).unwrap_or(NonZeroU32::MIN);
        let power = Power::ALL[self.random.below(kinds) as usize];
        let x = column as i32 * BRICK_WIDTH + BRICK_WIDTH / 2;
        let y = WALL_TOP + row as i32 * BRICK_HEIGHT + BRICK_HEIGHT / 2;
        self.field.falling.push(Falling::from(power, x, y));
    }

    /// Gives the effect of a caught capsule. A second catch of a timed
    /// one starts its time over.
    fn take_effect(&mut self, power: Power) {
        match power {
            Power::Wide => self.wide = WIDE_STEPS,
            Power::Easy => self.easy = EASY_STEPS,
            Power::Catch => self.catching = CATCH_STEPS,
            Power::Life => self.lives = (self.lives + 1).min(MOST_LIVES),
            Power::Triple => self.split_balls(),
        }
    }

    /// Splits each ball in flight into three, as far as [`MOST_BALLS`]
    /// allows.
    fn split_balls(&mut self) {
        let flying: Vec<Ball> =
            self.field.balls.iter().filter(|ball| ball.held.is_none()).cloned().collect();
        for ball in flying {
            for angle in [SPLIT_ANGLE, -SPLIT_ANGLE] {
                if self.field.balls.len() < MOST_BALLS {
                    self.field.balls.push(ball.turned(angle));
                }
            }
        }
    }

    /// Ends the level when only steel is left, and the life when the last
    /// ball is gone.
    fn settle(&mut self, events: &mut Vec<Event>) {
        if self.field.grid.breakable() == 0 {
            let level_number = self.level as u32 + 1;
            let last = self.is_last_level();
            let mut bonus = level_number * 100;
            if last {
                bonus += self.lives * POINTS_PER_LIFE_LEFT;
            }
            self.award(bonus, events);
            self.phase = Phase::Cleared;
            events.push(Event::Cleared { bonus, last });
            return;
        }
        if !self.field.balls.is_empty() {
            return;
        }
        self.lives -= 1;
        events.push(Event::LostLife { lives: self.lives });
        if self.lives == 0 {
            self.phase = Phase::Over;
            events.push(Event::Over);
        } else {
            self.begin_life();
        }
    }

    /// Goes on to the level after the one just cleared, keeping the score
    /// and the lives. Does nothing unless the level is cleared and is not
    /// the last.
    pub fn next_level(&mut self) {
        if self.phase != Phase::Cleared || self.is_last_level() {
            return;
        }
        self.level += 1;
        self.begin_level(&levels::all()[self.level]);
    }

    /// Ends the game where it stands, as leaving to the menu does.
    pub fn end(&mut self) {
        self.phase = Phase::Over;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{BALL_RADIUS, Cell, Grid, PADDLE_TOP};

    fn game_on(rows: &[&str]) -> Game {
        let mut game = Game::new(Speed::Normal, 0, Random::seeded(1));
        let cells: Vec<[Cell; 13]> = rows
            .iter()
            .map(|row| {
                let mut cells = [Cell::Empty; 13];
                for (cell, letter) in cells.iter_mut().zip(row.chars()) {
                    *cell = match letter {
                        '1' => Cell::Brick { strength: 1, left: 1, drops: false },
                        '2' => Cell::Brick { strength: 2, left: 2, drops: false },
                        '*' => Cell::Brick { strength: 1, left: 1, drops: true },
                        '#' => Cell::Steel,
                        _ => Cell::Empty,
                    };
                }
                cells
            })
            .collect();
        game.field.grid = Grid::from_rows(&cells);
        game
    }

    /// Runs steps until `wanted` finds an event or `limit` steps pass.
    fn run_until(game: &mut Game, limit: u32, wanted: impl Fn(&Event) -> bool) -> Vec<Event> {
        for _ in 0..limit {
            let events = game.step();
            if events.iter().any(&wanted) {
                return events;
            }
        }
        panic!("nothing happened in {limit} steps");
    }

    /// Puts the only ball in flight at (`x`, `y`) units, moving `(vx, vy)`.
    fn throw(game: &mut Game, x: i32, y: i32, vx: i32, vy: i32) {
        game.field.balls = vec![Ball::flying(x * UNIT, y * UNIT, vx, vy)];
    }

    #[test]
    fn a_new_game_starts_with_a_ball_waiting_on_the_paddle() {
        let game = Game::new(Speed::Normal, 0, Random::seeded(1));
        assert_eq!(game.lives(), 3);
        assert_eq!(game.score(), 0);
        assert!(game.is_holding_a_ball());
        assert!(!game.has_a_ball_in_play());
        let ball = &game.field().balls[0];
        assert_eq!(ball.y, (PADDLE_TOP - BALL_RADIUS) * UNIT);
    }

    #[test]
    fn the_ball_waits_for_a_launch_however_long_it_takes() {
        let mut game = Game::new(Speed::Normal, 0, Random::seeded(1));
        for _ in 0..STEPS_PER_SECOND * 60 {
            assert!(game.step().is_empty());
        }
        assert_eq!(game.lives(), 3);
        assert!(game.is_holding_a_ball());
    }

    #[test]
    fn a_launch_sends_the_ball_up_at_the_chosen_speed() {
        for speed in Speed::ALL {
            let mut game = Game::new(speed, 0, Random::seeded(1));
            game.launch();
            let ball = &game.field().balls[0];
            let length = (i64::from(ball.vx).pow(2) + i64::from(ball.vy).pow(2)).isqrt();
            let expected = speed.start() * i64::from(UNIT) / i64::from(STEPS_PER_SECOND);
            assert!((length - expected).abs() <= 1, "{speed:?}: {length} for {expected}");
            assert!(ball.vy < 0);
            assert!(game.has_a_ball_in_play());
        }
    }

    #[test]
    fn the_three_speeds_start_where_the_table_says() {
        assert_eq!(Speed::Relaxed.start(), 300);
        assert_eq!(Speed::Normal.start(), 380);
        assert_eq!(Speed::Fast.start(), 460);
        assert!(Speed::Relaxed.start() * 100 < Speed::Normal.start() * 80);
    }

    #[test]
    fn the_ball_speeds_up_four_percent_every_eight_paddle_hits() {
        let mut game = Game::new(Speed::Normal, 0, Random::seeded(1));
        for _ in 0..7 {
            game.note_paddle_hit();
        }
        assert_eq!(game.ball_speed(), 380);
        game.note_paddle_hit();
        assert_eq!(game.ball_speed(), 395);
        for _ in 0..8 {
            game.note_paddle_hit();
        }
        assert_eq!(game.ball_speed(), 411);
    }

    #[test]
    fn the_ball_never_goes_past_twice_its_starting_speed() {
        for speed in Speed::ALL {
            let mut game = Game::new(speed, 0, Random::seeded(1));
            for _ in 0..1000 {
                game.note_paddle_hit();
            }
            assert_eq!(game.ball_speed(), speed.start() * 2);
        }
    }

    #[test]
    fn a_life_or_a_level_starts_the_speed_over() {
        let mut game = game_on(&["1"]);
        for _ in 0..40 {
            game.note_paddle_hit();
        }
        assert!(game.ball_speed() > 380);
        game.begin_life();
        assert_eq!(game.ball_speed(), 380);
        for _ in 0..40 {
            game.note_paddle_hit();
        }
        game.begin_level(&levels::all()[1]);
        assert_eq!(game.ball_speed(), 380);
    }

    #[test]
    fn a_hit_scores_ten_points_and_a_breaking_hit_too() {
        let mut game = game_on(&["2.1"]);
        // Under the brick of column 0, row 0, moving straight up.
        throw(&mut game, 28, 120, 0, -300);
        let events = run_until(&mut game, 400, |event| matches!(event, Event::Hit { .. }));
        assert_eq!(events, [Event::Hit { column: 0, row: 0 }]);
        assert_eq!(game.score(), 10);
    }

    #[test]
    fn breaking_a_tough_brick_takes_two_hits() {
        let mut game = game_on(&["2.1"]);
        throw(&mut game, 28, 130, 0, -300);
        run_until(&mut game, 400, |event| matches!(event, Event::Hit { .. }));
        assert_eq!(game.field().grid.breakable(), 2);
        // The ball is sent back down and up again by hand.
        throw(&mut game, 28, 130, 0, -300);
        run_until(&mut game, 400, |event| matches!(event, Event::Broke { .. }));
        assert_eq!(game.field().grid.breakable(), 1);
        assert_eq!(game.score(), 20);
    }

    #[test]
    fn steel_scores_nothing_and_never_breaks() {
        let mut game = game_on(&["#1"]);
        throw(&mut game, 28, 130, 0, -300);
        for _ in 0..200 {
            let events = game.step();
            assert!(
                events
                    .iter()
                    .all(|event| !matches!(event, Event::Hit { .. } | Event::Broke { .. }))
            );
        }
        assert_eq!(game.score(), 0);
        assert_eq!(game.field().grid.cell(0, 0), Cell::Steel);
        assert!(game.field().balls[0].vy > 0);
    }

    #[test]
    fn clearing_a_level_scores_its_number_times_a_hundred() {
        let mut game = game_on(&["1"]);
        game.level = 2;
        throw(&mut game, 28, 130, 0, -300);
        let events = run_until(&mut game, 400, |event| matches!(event, Event::Cleared { .. }));
        assert!(events.contains(&Event::Cleared { bonus: 300, last: false }));
        assert_eq!(game.score(), 10 + 300);
        assert_eq!(game.phase(), Phase::Cleared);
    }

    #[test]
    fn a_level_with_only_steel_left_is_cleared() {
        let mut game = game_on(&["1#"]);
        throw(&mut game, 28, 130, 0, -300);
        run_until(&mut game, 400, |event| matches!(event, Event::Cleared { .. }));
        assert_eq!(game.field().grid.cell(1, 0), Cell::Steel);
    }

    #[test]
    fn clearing_the_last_level_adds_fifty_for_each_life_left() {
        let mut game = game_on(&["1"]);
        game.level = levels::all().len() - 1;
        game.lives = 4;
        throw(&mut game, 28, 130, 0, -300);
        let events = run_until(&mut game, 400, |event| matches!(event, Event::Cleared { .. }));
        let bonus = 20 * 100 + 4 * 50;
        assert!(events.contains(&Event::Cleared { bonus, last: true }));
        game.next_level();
        assert_eq!(game.phase(), Phase::Cleared, "there is no level after the last");
    }

    #[test]
    fn the_next_level_keeps_the_score_and_the_lives() {
        let mut game = game_on(&["1"]);
        game.lives = 2;
        throw(&mut game, 28, 130, 0, -300);
        run_until(&mut game, 400, |event| matches!(event, Event::Cleared { .. }));
        let score = game.score();
        game.next_level();
        assert_eq!(game.level_index(), 1);
        assert_eq!(game.score(), score);
        assert_eq!(game.lives(), 2);
        assert_eq!(game.phase(), Phase::Playing);
        assert!(game.is_holding_a_ball());
    }

    #[test]
    fn losing_the_last_ball_costs_a_life_and_puts_a_ball_on_the_paddle() {
        let mut game = game_on(&["1"]);
        throw(&mut game, 28, 500, 0, 300);
        game.field.paddle.center = 600 * UNIT;
        game.paddle_target = 600 * UNIT;
        let events = run_until(&mut game, 400, |event| matches!(event, Event::LostLife { .. }));
        assert!(events.contains(&Event::LostBall));
        assert!(events.contains(&Event::LostLife { lives: 2 }));
        assert!(game.is_holding_a_ball());
        assert_eq!(game.phase(), Phase::Playing);
    }

    #[test]
    fn losing_the_last_life_ends_the_game() {
        let mut game = game_on(&["1"]);
        game.lives = 1;
        throw(&mut game, 28, 500, 0, 300);
        game.field.paddle.center = 600 * UNIT;
        game.paddle_target = 600 * UNIT;
        let events = run_until(&mut game, 400, |event| matches!(event, Event::Over));
        assert!(events.contains(&Event::LostLife { lives: 0 }));
        assert_eq!(game.phase(), Phase::Over);
        assert!(game.step().is_empty());
    }

    #[test]
    fn a_life_comes_with_every_ten_thousand_points_and_five_is_the_most() {
        let mut game = game_on(&["1"]);
        let mut events = Vec::new();
        game.award(9_990, &mut events);
        assert_eq!(game.lives(), 3);
        game.award(10, &mut events);
        assert_eq!(game.lives(), 4);
        assert_eq!(events, [Event::ExtraLife]);
        game.award(10_000, &mut events);
        assert_eq!(game.lives(), 5);
        game.award(10_000, &mut events);
        assert_eq!(game.lives(), 5);
        assert_eq!(events.len(), 2);
        game.award(10_000, &mut events);
        assert_eq!(game.next_extra_life, 50_000);
    }

    #[test]
    fn a_capsule_brick_always_drops_a_capsule() {
        let mut game = game_on(&["*"]);
        game.maybe_drop(0, 0, true);
        assert_eq!(game.field().falling.len(), 1);
        let capsule = &game.field().falling[0];
        assert_eq!(capsule.x, 28 * UNIT);
        assert_eq!(capsule.y, (WALL_TOP + 12) * UNIT);
    }

    #[test]
    fn about_one_broken_brick_in_seven_drops_a_capsule() {
        let mut game = game_on(&["1"]);
        let mut drops = 0;
        for _ in 0..7000 {
            game.field.falling.clear();
            game.maybe_drop(0, 0, false);
            drops += game.field.falling.len();
        }
        assert!((850..1150).contains(&drops), "{drops} drops in 7000");
    }

    #[test]
    fn at_most_two_capsules_fall_at_once() {
        let mut game = game_on(&["1"]);
        for _ in 0..5 {
            game.maybe_drop(0, 0, true);
        }
        assert_eq!(game.field().falling.len(), 2);
    }

    #[test]
    fn the_same_seed_drops_the_same_capsules() {
        let drops = |seed| {
            let mut game = Game::new(Speed::Normal, 0, Random::seeded(seed));
            (0..200)
                .map(|_| {
                    game.field.falling.clear();
                    game.maybe_drop(3, 2, false);
                    game.field.falling.first().map(|capsule| capsule.power)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(drops(7), drops(7));
        assert_ne!(drops(7), drops(8));
    }

    #[test]
    fn a_capsule_falls_at_140_units_a_second() {
        let mut game = game_on(&["1"]);
        game.field.falling.push(Falling::from(Power::Wide, 100, 200));
        game.field.balls.clear();
        game.field.balls.push(Ball::resting(&game.field.paddle, 0));
        for _ in 0..STEPS_PER_SECOND {
            game.step();
        }
        assert_eq!(game.field().falling[0].y, 340 * UNIT);
    }

    #[test]
    fn a_wide_capsule_widens_the_paddle_for_twenty_seconds() {
        let mut game = game_on(&["1"]);
        game.take_effect(Power::Wide);
        game.step();
        assert_eq!(game.field().paddle.width, 144);
        for _ in 0..WIDE_STEPS - 2 {
            game.step();
        }
        assert_eq!(game.field().paddle.width, 144);
        game.step();
        assert_eq!(game.field().paddle.width, 96);
    }

    #[test]
    fn an_easy_capsule_slows_the_balls_to_seventy_percent_for_fifteen_seconds() {
        let mut game = game_on(&["1"]);
        game.launch();
        let before = game.field().balls[0].clone();
        game.take_effect(Power::Easy);
        game.step();
        let after = &game.field().balls[0];
        let length = |ball: &Ball| (i64::from(ball.vx).pow(2) + i64::from(ball.vy).pow(2)).isqrt();
        let expected = length(&before) * 70 / 100;
        assert!((length(after) - expected).abs() <= 2, "{} for {expected}", length(after));
        assert_eq!(game.timer(Power::Easy).unwrap().total, 15 * 240);
        for _ in 0..EASY_STEPS {
            game.step();
            if game.phase() != Phase::Playing {
                break;
            }
        }
        assert!(game.timer(Power::Easy).is_none());
        assert_eq!(game.ball_speed(), 380);
    }

    #[test]
    fn a_triple_capsule_splits_each_ball_in_flight_into_three() {
        let mut game = game_on(&["1"]);
        throw(&mut game, 300, 400, 100, -300);
        game.take_effect(Power::Triple);
        assert_eq!(game.field().balls.len(), 3);
        let directions: Vec<(i32, i32)> =
            game.field().balls.iter().map(|ball| (ball.vx.signum(), ball.vy.signum())).collect();
        assert!(directions.iter().all(|&(_, vy)| vy == -1));
        assert_ne!(game.field().balls[1].vx, game.field().balls[2].vx);
    }

    #[test]
    fn there_are_never_more_than_nine_balls() {
        let mut game = game_on(&["1"]);
        throw(&mut game, 300, 400, 100, -300);
        for _ in 0..5 {
            game.take_effect(Power::Triple);
        }
        assert_eq!(game.field().balls.len(), 9);
    }

    #[test]
    fn a_life_capsule_adds_a_life_up_to_five() {
        let mut game = game_on(&["1"]);
        for _ in 0..4 {
            game.take_effect(Power::Life);
        }
        assert_eq!(game.lives(), 5);
    }

    #[test]
    fn a_second_catch_of_a_timed_capsule_starts_its_time_over() {
        let mut game = game_on(&["1"]);
        game.take_effect(Power::Catch);
        for _ in 0..1000 {
            game.step();
        }
        let left = game.timer(Power::Catch).unwrap().left;
        assert_eq!(left, CATCH_STEPS - 1000);
        game.take_effect(Power::Catch);
        assert_eq!(game.timer(Power::Catch).unwrap().left, CATCH_STEPS);
    }

    #[test]
    fn a_caught_capsule_scores_fifty_and_is_told() {
        let mut game = game_on(&["1"]);
        let x = game.field().paddle.center / UNIT;
        game.field.falling.push(Falling::from(Power::Life, x, PADDLE_TOP - 30));
        let events = run_until(&mut game, 400, |event| matches!(event, Event::Caught(_)));
        assert!(events.contains(&Event::Caught(Power::Life)));
        assert_eq!(game.score(), 50);
        assert_eq!(game.lives(), 4);
    }

    #[test]
    fn a_missed_capsule_is_gone() {
        let mut game = game_on(&["1"]);
        game.field.paddle.center = 600 * UNIT;
        game.paddle_target = 600 * UNIT;
        game.field.falling.push(Falling::from(Power::Life, 40, PADDLE_TOP - 30));
        for _ in 0..STEPS_PER_SECOND * 3 {
            game.step();
        }
        assert!(game.field().falling.is_empty());
        assert_eq!(game.score(), 0);
    }

    #[test]
    fn catch_holds_the_ball_where_it_lands_until_it_is_sent_on() {
        let mut game = game_on(&["1"]);
        game.take_effect(Power::Catch);
        let center = game.field().paddle.center;
        throw(&mut game, center / UNIT + 20, 480, 0, 300);
        for _ in 0..400 {
            game.step();
            if game.field.balls[0].held.is_some() {
                break;
            }
        }
        let offset = game.field().balls[0].held.unwrap();
        assert!((offset - 20 * UNIT).abs() <= UNIT, "{offset}");
        assert!(game.is_holding_a_ball());
        game.move_paddle_to(400 * UNIT);
        for _ in 0..30 {
            game.step();
        }
        let ball = &game.field().balls[0];
        assert_eq!(ball.x, game.field().paddle.center + offset);
        game.launch();
        assert!(game.field().balls[0].held.is_none());
        assert!(game.field().balls[0].vy < 0);
        assert!(game.field().balls[0].vx > 0, "a ball held right of the middle goes right");
    }

    #[test]
    fn a_lost_life_ends_every_effect() {
        let mut game = game_on(&["1"]);
        for power in [Power::Wide, Power::Easy, Power::Catch] {
            game.take_effect(power);
        }
        throw(&mut game, 28, 500, 0, 300);
        game.field.paddle.center = 600 * UNIT;
        game.paddle_target = 600 * UNIT;
        run_until(&mut game, 400, |event| matches!(event, Event::LostLife { .. }));
        for power in [Power::Wide, Power::Easy, Power::Catch] {
            assert!(game.timer(power).is_none(), "{power:?} still works");
        }
        assert_eq!(game.field().paddle.width, 96);
    }

    #[test]
    fn the_keyboard_paddle_reaches_900_units_a_second_in_an_eighth_of_a_second() {
        let mut game = game_on(&["1"]);
        let start = game.field().paddle.center;
        game.set_keys(false, true, false);
        let mut speeds = Vec::new();
        let mut last = start;
        for _ in 0..40 {
            game.step();
            speeds.push(game.field().paddle.center - last);
            last = game.field().paddle.center;
        }
        let top = 900 * 256 / 240;
        assert!(speeds[0] < top / 10);
        assert_eq!(speeds[29], top);
        assert_eq!(speeds[39], top);
        assert!(speeds[28] < top);
    }

    #[test]
    fn the_keyboard_paddle_stops_the_moment_the_key_comes_up() {
        let mut game = game_on(&["1"]);
        game.set_keys(true, false, false);
        for _ in 0..10 {
            game.step();
        }
        game.set_keys(false, false, false);
        let before = game.field().paddle.center;
        game.step();
        assert_eq!(game.field().paddle.center, before);
    }

    #[test]
    fn shift_makes_the_keyboard_paddle_slow_and_fine() {
        let mut fast = game_on(&["1"]);
        let mut slow = game_on(&["1"]);
        fast.set_keys(false, true, false);
        slow.set_keys(false, true, true);
        for _ in 0..60 {
            fast.step();
            slow.step();
        }
        let start = 364 * UNIT;
        let (fast_by, slow_by) =
            (fast.field().paddle.center - start, slow.field().paddle.center - start);
        assert!(slow_by * 2 < fast_by, "{slow_by} against {fast_by}");
    }

    #[test]
    fn the_paddle_stays_inside_the_field() {
        let mut game = game_on(&["1"]);
        game.move_paddle_to(-5000 * UNIT);
        game.step();
        assert_eq!(game.field().paddle.center, 48 * UNIT);
        game.move_paddle_by(90_000 * UNIT);
        game.step();
        assert_eq!(game.field().paddle.center, (728 - 48) * UNIT);
    }

    #[test]
    fn a_game_that_is_over_or_cleared_does_not_step() {
        let mut game = game_on(&["1"]);
        game.end();
        game.launch();
        assert!(game.step().is_empty());
        assert!(!game.has_a_ball_in_play());
    }

    /// A paddle that follows the lowest ball, aims at a different part of
    /// itself on each hit, and sends the ball on whenever it holds one.
    fn robot_clears(level: usize) -> u32 {
        let mut game = Game::new(Speed::Normal, level, Random::seeded(level as u64 + 11));
        let aims = [-30, 24, -12, 36, 0, -36, 12, 30];
        for step in 0..10 * 60 * STEPS_PER_SECOND {
            if game.is_holding_a_ball() {
                game.launch();
            }
            let lowest = game
                .field()
                .balls
                .iter()
                .filter(|ball| ball.held.is_none())
                .max_by_key(|ball| ball.y);
            if let Some(ball) = lowest {
                let aim = aims[game.paddle_hits as usize % aims.len()] * UNIT;
                game.move_paddle_to(ball.x - aim);
            }
            let events = game.step();
            if events.iter().any(|event| matches!(event, Event::Cleared { .. })) {
                return step;
            }
            assert_ne!(
                game.phase(),
                Phase::Over,
                "the robot lost every life on level {}",
                level + 1
            );
        }
        panic!("the robot did not clear level {} in ten minutes", level + 1);
    }

    #[test]
    fn a_robot_that_follows_the_ball_clears_every_level_within_ten_minutes() {
        for level in 0..levels::all().len() {
            let steps = robot_clears(level);
            assert!(steps < 10 * 60 * STEPS_PER_SECOND);
        }
    }
}
