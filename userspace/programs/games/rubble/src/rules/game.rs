// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game under way: steps and what each step brings.

use std::fmt;

use dukui::Random;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::ball::{Ball, MOST_BALLS, Paddle, Rest};
use super::bricks::{Brick, Bricks, Hit};
use super::capsule::{self, CAPSULE_POINTS, Capsule, Lasting, MOST_CAPSULES};
use super::fall::{self, Fall};
use super::field::{BALL, HEIGHT, Point, UNIT, middle};
use super::sweep::{self, Met, Obstacles};
use super::way::{DEGREE, Way};
use super::{Choice, Help, Power};
use crate::levels;
use crate::walls::{CELLS, Cell, Material, Wall, faults};

/// The steps of a second.
pub const STEPS: u32 = 240;

/// The points of a brick that a ball breaks.
const BRICK_POINTS: u32 = 10;
/// The points for a cleared level, times its number, and for each life left.
const LEVEL_POINTS: u32 = 100;
const LIFE_POINTS: u32 = 50;
/// A life comes with every so many points.
const LIFE_EVERY: u32 = 10_000;
/// The most lives, unless help gave more to begin with.
const MOST_LIVES: u8 = 5;
/// The balls are faster after every so many touches of the paddle, this many
/// times at most.
const FASTER_EVERY: u32 = 8;
const MOST_FASTER: u32 = 2;
/// How long nothing is hit until the paddle sends a ball toward one of the
/// last bricks, how many of them are the last, and how far from its own way.
const UNHIT: u32 = 15 * STEPS;
const LAST_BRICKS: usize = 3;
const AIM: i32 = 12;
/// How long a ball touches nothing that counts until it is turned out of its
/// circle, and by how much at each bounce.
pub(super) const ASTRAY: u32 = 10 * STEPS;
const OUT_OF_CIRCLE: i32 = 4 * DEGREE;
/// How far a triple's two others lean from the ball they come from, and how
/// far beside it they lie on the paddle.
const TRIPLE: i32 = 15 * DEGREE;
const TRIPLE_BESIDE: i32 = 2 * BALL * UNIT;
/// A step takes a ball some two units far, in which it can meet two faces and
/// the panes of glass at one corner. Nothing goes on forever, whatever a
/// kept game holds.
const MOST_MEETINGS: usize = 8;

/// What the person does in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    /// Where the pointer puts the middle of the paddle, in
    /// [`super::field::UNIT`]s from the left; none while it doesn't move. A
    /// loop that gets the pointer's own motion adds it to where the paddle
    /// is ([`super::seen::Paddle::at`]).
    pub place: Option<i32>,
    /// Whether the key for the left is held.
    pub left: bool,
    /// Whether the key for the right is held.
    pub right: bool,
    /// Whether Shift is held, for small steps.
    pub slow: bool,
    /// Whether every ball on the paddle is sent off.
    pub send: bool,
}

/// Where a game stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Every ball lies on the paddle, and the person sends them.
    Waiting,
    /// A ball flies.
    Playing,
    /// A level of the journey is cleared; [`Game::go_on`] brings the next.
    Cleared,
    /// The game is over.
    Over(Ending),
}

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    /// The last life is lost.
    NoLives,
    /// The one wall that was played is cleared.
    WallCleared,
    /// The last level of the journey is cleared.
    JourneyDone,
}

/// Why there is no such game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The journey has no level of this number.
    NoSuchLevel,
    /// The wall has [`faults`].
    Faulty,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refused::NoSuchLevel => "the journey has no level of this number",
            Refused::Faulty => "a wall can only be played when nothing is wrong with it",
        })
    }
}

impl std::error::Error for Refused {}

/// What a ball bounces off without breaking anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// The paddle.
    Paddle,
    /// A side of the field.
    Side,
    /// The top of the field.
    Top,
    /// The ground, which is solid with help.
    Ground,
    /// An iron brick.
    Iron(Cell),
}

/// What a falling brick bursts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Floor {
    /// The paddle.
    Paddle,
    /// The ground.
    Ground,
}

/// What happened in a step. Balls, falls and capsules are told by their
/// numbers in [`super::seen::Seen`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A ball left the paddle on which it lay.
    Sent {
        /// Which.
        ball: u32,
    },
    /// A ball bounced.
    Bounced {
        /// Which.
        ball: u32,
        /// Where its middle was.
        at: Point,
        /// What it bounced off.
        off: Surface,
    },
    /// Catch holds a ball on the paddle.
    Held {
        /// Which.
        ball: u32,
    },
    /// The balls are faster from now on.
    Faster,
    /// A ball cracked stone.
    Cracked {
        /// Which.
        ball: u32,
        /// The brick.
        cell: Cell,
    },
    /// A ball broke a brick.
    Broke {
        /// Which.
        ball: u32,
        /// Where the brick was.
        cell: Cell,
        /// What it was.
        brick: Brick,
        /// The points it brought.
        points: u32,
    },
    /// Bricks came loose and fall.
    Loose {
        /// The fall, which [`super::seen::Seen::falls`] has from now on.
        fall: u32,
        /// How many bricks.
        bricks: u32,
        /// The points they brought.
        points: u32,
    },
    /// A falling brick burst.
    Burst {
        /// What it was.
        brick: Brick,
        /// Where its middle was.
        at: Point,
        /// What it burst on.
        on: Floor,
    },
    /// A capsule came out of a brick.
    CapsuleCame {
        /// Which.
        capsule: u32,
        /// What is in it.
        power: Power,
    },
    /// The paddle caught a capsule.
    Caught {
        /// What was in it. One that lasts begins, or begins again.
        power: Power,
        /// Where its middle was.
        at: Point,
        /// The points it brought.
        points: u32,
    },
    /// A capsule fell under the field.
    Missed {
        /// What was in it.
        power: Power,
    },
    /// The time of a power is over.
    PowerOver(Power),
    /// A ball fell under the field.
    BallLost {
        /// Where its middle was.
        at: Point,
    },
    /// The last ball is lost, and with it a life and every power.
    LostLife {
        /// The lives left.
        left: u8,
    },
    /// A life was won, by a capsule or by points.
    WonLife {
        /// The lives there are.
        lives: u8,
    },
    /// The wall is cleared, which ends every power.
    Cleared {
        /// The points for that.
        points: u32,
    },
    /// The game is over.
    Ended(Ending),
}

/// Whether a game goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Stage {
    Play,
    Cleared,
    Over(Ending),
}

/// A game under way, which serde keeps whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Game {
    pub(super) choice: Choice,
    /// The wall at hand, whole.
    pub(super) wall: Wall,
    /// Its number in the journey; 0 for a person's own.
    pub(super) level: u8,
    pub(super) bricks: Bricks,
    pub(super) falls: Vec<Fall>,
    /// At least one while the game goes on.
    pub(super) balls: Vec<Ball>,
    pub(super) paddle: Paddle,
    /// Those that fall, and those that wait until fewer do.
    pub(super) capsules: Vec<Capsule>,
    pub(super) waiting: Vec<Capsule>,
    pub(super) lasting: Lasting,
    pub(super) stage: Stage,
    pub(super) random: Random,
    /// The number of the last ball, fall or capsule.
    pub(super) numbers: u32,
    pub(super) score: u32,
    /// The score with which the wall at hand began.
    pub(super) score_before: u32,
    pub(super) lives: u8,
    /// The touches of the paddle that make the balls faster.
    pub(super) touches: u32,
    /// The steps in which a ball flew since one hit a brick that breaks.
    pub(super) unhit: u32,
    /// The steps in which a ball flew.
    pub(super) played: u32,
    /// The bricks that balls broke and that fell, in the whole game.
    pub(super) broken: u32,
    pub(super) fallen: u32,
    /// The most bricks that fell at once out of the wall at hand.
    pub(super) largest_fall: u32,
    pub(super) help: Help,
    /// Whether the game ever had help.
    pub(super) helped: bool,
    /// Whether the paddle sends a ball toward the last bricks.
    pub(super) finds_last: bool,
}

impl Game {
    /// A new game of `choice`, whose capsules follow from `seed`.
    ///
    /// # Errors
    ///
    /// A level that isn't there, or a wall that can't be played.
    pub fn new(choice: Choice, help: Help, seed: u64) -> Result<Game, Refused> {
        let (wall, level) = match &choice {
            Choice::Journey { level, .. } | Choice::Level { number: level, .. } => {
                (levels::level(*level).ok_or(Refused::NoSuchLevel)?, *level)
            }
            Choice::Wall { wall, .. } => {
                if !faults(wall).is_empty() {
                    return Err(Refused::Faulty);
                }
                (Wall::clone(wall), 0)
            }
        };
        let help = help.within_bounds();
        let paddle = Paddle::new(help.wide_paddle);
        Ok(Game {
            choice,
            bricks: Bricks::of(&wall),
            wall,
            level,
            falls: Vec::new(),
            balls: vec![Ball::new(1, &paddle)],
            paddle,
            capsules: Vec::new(),
            waiting: Vec::new(),
            lasting: Lasting::default(),
            stage: Stage::Play,
            random: Random::from_seed(seed),
            numbers: 1,
            score: 0,
            score_before: 0,
            lives: help.lives,
            touches: 0,
            unhit: 0,
            played: 0,
            broken: 0,
            fallen: 0,
            largest_fall: 0,
            help,
            helped: help.is_help(),
            finds_last: true,
        })
    }

    /// The way to play that was chosen.
    #[must_use]
    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    /// Where the game stands.
    #[must_use]
    pub fn status(&self) -> Status {
        match self.stage {
            Stage::Play if self.balls.iter().all(|ball| ball.rest.is_some()) => Status::Waiting,
            Stage::Play => Status::Playing,
            Stage::Cleared => Status::Cleared,
            Stage::Over(ending) => Status::Over(ending),
        }
    }

    /// The help the game is played with now.
    #[must_use]
    pub fn help(&self) -> Help {
        self.help
    }

    /// Changes the help of a game under way. Lives that are added or taken
    /// away count at once. A game that had help once stays marked, and one
    /// that is over takes none.
    pub fn set_help(&mut self, help: Help) {
        if matches!(self.stage, Stage::Over(_)) {
            return;
        }
        let help = help.within_bounds();
        self.lives = (self.lives + help.lives).saturating_sub(self.help.lives).max(1);
        self.help = help;
        self.helped |= help.is_help();
        self.lives = self.lives.min(self.most_lives());
        self.paddle.helped = help.wide_paddle;
        self.paddle.stay();
    }

    /// Marks the game as played with help for what was not the person's own
    /// doing, such as an AI client's.
    pub fn mark_helped(&mut self) {
        self.helped = true;
    }

    /// Whether the paddle sends a ball toward one of the last three bricks
    /// when nothing was hit for 15 seconds. It does unless the person turns
    /// it off, which is no matter of help.
    pub fn set_finds_last(&mut self, finds: bool) {
        self.finds_last = finds;
    }

    /// Goes on from a cleared level to the next, and answers whether there
    /// was one to go on from.
    pub fn go_on(&mut self) -> bool {
        let next = self.level + 1;
        let Some(wall) = levels::level(next).filter(|_| self.stage == Stage::Cleared) else {
            return false;
        };
        self.bricks = Bricks::of(&wall);
        self.wall = wall;
        self.level = next;
        self.stage = Stage::Play;
        self.falls.clear();
        self.score_before = self.score;
        self.largest_fall = 0;
        self.unhit = 0;
        self.new_ball();
        true
    }

    /// Lets a 240th of a second go by with what the person does in it, and
    /// says what happened, in its order. While the wall is cleared or the
    /// game over, what falls goes on falling and nothing else moves.
    pub fn step(&mut self, input: Input) -> impl Iterator<Item = Event> + use<> {
        let mut events = Vec::new();
        self.stand();
        if self.stage == Stage::Play {
            self.paddle.go(input);
            // A bar that is held on the strip stands for time that is.
            if self.status() == Status::Playing {
                self.pass_time(&mut events);
            }
            if input.send {
                self.send(&mut events);
            }
            self.drop_capsules(&mut events);
        }
        self.fall(&mut events);
        if self.stage == Stage::Play {
            self.fly(&mut events);
        }
        events.into_iter()
    }

    /// Makes the places after the last step those before this one.
    fn stand(&mut self) {
        self.paddle.was = self.paddle.at;
        for ball in &mut self.balls {
            ball.was = ball.at;
        }
        for capsule in &mut self.capsules {
            capsule.was = capsule.at;
        }
        for fall in &mut self.falls {
            fall.was = fall.down;
        }
    }

    /// A number that nothing else has.
    fn number(&mut self) -> u32 {
        self.numbers = self.numbers.wrapping_add(1);
        self.numbers
    }

    /// The longest time a ball has touched nothing that counts.
    #[cfg(test)]
    pub(crate) fn longest_astray(&self) -> u32 {
        self.balls.iter().map(|ball| ball.astray).max().unwrap_or(0)
    }

    /// How far a ball flies in a step.
    pub(super) fn length(&self) -> i32 {
        let faster = (self.touches / FASTER_EVERY).min(MOST_FASTER);
        let units = i64::from(self.choice.speed().units()) * i64::from(UNIT);
        let easy = if self.lasting.has(Power::Easy) { 70 } else { 100 };
        let percent = i64::from(self.help.speed) * easy;
        (units * 104_i64.pow(faster) / 100_i64.pow(faster) * percent / 10_000 / i64::from(STEPS))
            as i32
    }

    fn most_lives(&self) -> u8 {
        self.help.lives.max(MOST_LIVES)
    }

    /// Adds points, and the lives that come with them.
    fn add(&mut self, points: u32, events: &mut Vec<Event>) {
        let before = self.score / LIFE_EVERY;
        self.score = self.score.saturating_add(points);
        for _ in before..self.score / LIFE_EVERY {
            self.win_life(events);
        }
    }

    fn win_life(&mut self, events: &mut Vec<Event>) {
        if self.lives < self.most_lives() {
            self.lives += 1;
            events.push(Event::WonLife { lives: self.lives });
        }
    }

    /// Ends every power that lasts.
    fn end_powers(&mut self) {
        self.lasting = Lasting::default();
        self.paddle.wide = false;
    }

    /// Puts a new ball on the paddle, as slow as the first one.
    fn new_ball(&mut self) {
        self.touches = 0;
        let number = self.number();
        self.balls = vec![Ball::new(number, &self.paddle)];
    }

    /// Lets the time of the powers go by.
    fn pass_time(&mut self, events: &mut Vec<Event>) {
        for power in self.lasting.tick() {
            events.push(Event::PowerOver(power));
            match power {
                Power::Wide => self.paddle.wide = false,
                Power::Catch => self.send(events),
                Power::Easy | Power::Triple | Power::Life => {}
            }
        }
    }

    /// Sends every ball that lies on the paddle.
    fn send(&mut self, events: &mut Vec<Event>) {
        for index in 0..self.balls.len() {
            let mut ball = self.balls[index];
            let Some(rest) = ball.rest.take() else { continue };
            let at = self.paddle.resting(rest);
            let way = match rest {
                Rest::New => self.paddle.sends_new(),
                Rest::Held(_) => self.paddle.sends(at),
            };
            ball.at = at;
            ball.way = self.toward_the_last(at, way);
            ball.astray = 0;
            self.balls[index] = ball;
            events.push(Event::Sent { ball: ball.number });
        }
    }

    fn drop_capsules(&mut self, events: &mut Vec<Event>) {
        for capsule in &mut self.capsules {
            capsule.fall();
        }
        for capsule in std::mem::take(&mut self.capsules) {
            if capsule.is_caught(&self.paddle) {
                let (power, at) = (capsule.power, capsule.at);
                events.push(Event::Caught { power, at, points: CAPSULE_POINTS });
                self.add(CAPSULE_POINTS, events);
                self.take(power, events);
            } else if capsule.is_gone() {
                events.push(Event::Missed { power: capsule.power });
            } else {
                self.capsules.push(capsule);
            }
        }
        while self.capsules.len() < MOST_CAPSULES && !self.waiting.is_empty() {
            let capsule = self.waiting.remove(0);
            let (number, power) = (capsule.number, capsule.power);
            self.capsules.push(capsule);
            events.push(Event::CapsuleCame { capsule: number, power });
        }
    }

    /// Does what a caught capsule brings.
    fn take(&mut self, power: Power, events: &mut Vec<Event>) {
        self.lasting.start(power);
        match power {
            Power::Wide => {
                self.paddle.wide = true;
                self.paddle.stay();
            }
            Power::Triple => self.triple(),
            Power::Life => self.win_life(events),
            Power::Easy | Power::Catch => {}
        }
    }

    /// Makes each ball three, as far as there may be more.
    fn triple(&mut self) {
        // The paddle has moved in this step, and what lies on it goes along.
        for ball in &mut self.balls {
            ball.at = ball.rest.map_or(ball.at, |rest| self.paddle.resting(rest));
        }
        for index in 0..self.balls.len() {
            let ball = self.balls[index];
            for side in [-1, 1] {
                if self.balls.len() == MOST_BALLS {
                    return;
                }
                let number = self.number();
                self.balls.push(Ball { number, ..self.beside(ball, side) });
            }
        }
    }

    /// `ball` a little to the `side`, or as near to it as there is none yet:
    /// two in one place on one way would look like one from then on.
    fn beside(&self, ball: Ball, side: i32) -> Ball {
        let most = 2 * MOST_BALLS as i32;
        let steps = move || (1..=most).flat_map(move |step| [step * side, -step * side]);
        if ball.rest.is_none() {
            let is_free = |other: &Ball| {
                self.balls.iter().all(|ball| (ball.at, ball.way) != (other.at, other.way))
            };
            let ways = steps().map(|step| ball.way.leaning(step * TRIPLE));
            let mut balls = ways.map(|way| Ball { way, ..ball });
            return balls.find(is_free).unwrap_or(ball);
        }
        // Side by side, or closer where nine lie on a short paddle.
        let mut places = [1, 2, 4].into_iter().flat_map(|part| {
            let apart = TRIPLE_BESIDE / part;
            let place = move |step: i32| Point { x: ball.at.x + step * apart, ..ball.at };
            let laid = move |step| self.paddle.hold(place(step));
            steps().map(laid).filter(move |&rest| {
                let x = self.paddle.resting(rest).x;
                self.balls.iter().all(|other| (other.at.x - x).abs() >= apart)
            })
        });
        let rest = places.next().or(ball.rest);
        Ball { rest, at: rest.map_or(ball.at, |rest| self.paddle.resting(rest)), ..ball }
    }

    /// Lets what is loose fall, and bricks burst.
    fn fall(&mut self, events: &mut Vec<Event>) {
        for fall in &mut self.falls {
            for (brick, at, on) in fall.fall(&self.paddle) {
                events.push(Event::Burst { brick, at, on });
            }
        }
        self.falls.retain(|fall| !fall.bricks.is_empty());
    }

    /// Moves every ball, and takes a life when none is left.
    fn fly(&mut self, events: &mut Vec<Event>) {
        if self.balls.iter().any(|ball| ball.rest.is_none()) {
            self.played = self.played.saturating_add(1);
            self.unhit = self.unhit.saturating_add(1);
        }
        let length = self.length();
        for index in 0..self.balls.len() {
            if let Some(rest) = self.balls[index].rest {
                self.balls[index].at = self.paddle.resting(rest);
                continue;
            }
            self.balls[index] = self.fly_one(self.balls[index], length, events);
            if self.bricks.left() == 0 {
                break;
            }
        }
        self.balls.retain(|ball| {
            let lost = ball.at.y >= (HEIGHT + BALL) * UNIT;
            if lost {
                events.push(Event::BallLost { at: ball.at });
            }
            !lost
        });
        if self.bricks.left() == 0 {
            self.clear(events);
        } else if self.balls.is_empty() {
            self.lose_life(events);
        }
    }

    /// Moves `ball` by `length`, from one thing it meets to the next.
    fn fly_one(&mut self, mut ball: Ball, length: i32, events: &mut Vec<Event>) -> Ball {
        ball.astray = ball.astray.saturating_add(1);
        let mut left = length;
        for _ in 0..MOST_MEETINGS {
            let by = ball.way.go(left);
            let obstacles = Obstacles {
                bricks: &self.bricks,
                paddle: Some(&self.paddle),
                ground: self.help.solid_ground,
            };
            let Some(meeting) = sweep::first(ball.at, by, left, obstacles) else {
                ball.at = Point { x: ball.at.x + by.0, y: ball.at.y + by.1 };
                break;
            };
            (ball.at, left) = (meeting.at, meeting.left);
            let off = match meeting.what {
                Met::Brick(cell) => {
                    if let Some(brick) = self.bricks.at(cell).filter(|b| b.material.breaks()) {
                        ball.astray = 0;
                        if brick.material != Material::Glass {
                            ball.way = ball.way.off(meeting.upright);
                        }
                        self.hit(ball.number, cell, brick, events);
                        if self.bricks.left() == 0 {
                            break;
                        }
                        continue;
                    }
                    Surface::Iron(cell)
                }
                Met::Side => Surface::Side,
                Met::Top => Surface::Top,
                Met::Ground => Surface::Ground,
                Met::Paddle => {
                    self.touch(&mut ball, events);
                    if ball.rest.is_some() {
                        break;
                    }
                    continue;
                }
            };
            ball.way = ball.way.off(meeting.upright);
            events.push(Event::Bounced { ball: ball.number, at: ball.at, off });
            if ball.astray >= ASTRAY {
                out_of_circle(&mut ball);
            }
        }
        ball
    }

    /// Sends a ball back that touches the paddle, or holds it.
    fn touch(&mut self, ball: &mut Ball, events: &mut Vec<Event>) {
        ball.astray = 0;
        if self.lasting.has(Power::Catch) {
            let rest = self.paddle.hold(ball.at);
            ball.at = self.paddle.resting(rest);
            ball.rest = Some(rest);
            events.push(Event::Held { ball: ball.number });
        } else {
            ball.way = self.toward_the_last(ball.at, self.paddle.sends(ball.at));
            let off = Surface::Paddle;
            events.push(Event::Bounced { ball: ball.number, at: ball.at, off });
        }
        self.touches = self.touches.saturating_add(1);
        if self.touches.is_multiple_of(FASTER_EVERY) && self.touches / FASTER_EVERY <= MOST_FASTER {
            events.push(Event::Faster);
        }
    }

    /// The way for a ball that leaves the paddle at `from` on `way`: that
    /// one, or, when nobody hits the last bricks, the nearest that leads to
    /// one straight or by one bounce off a side or the top.
    pub(super) fn toward_the_last(&self, from: Point, way: Way) -> Way {
        let few = (1..=LAST_BRICKS).contains(&self.bricks.left());
        if !self.finds_last || !few || self.unhit < UNHIT {
            return way;
        }
        let ways = (0..=AIM).flat_map(|off| [off * DEGREE, -off * DEGREE]);
        ways.map(|off| way.leaning(off)).find(|&way| self.leads_to_brick(from, way)).unwrap_or(way)
    }

    /// Whether a ball that flies from `from` on `way` hits a brick that
    /// breaks before it has bounced twice.
    pub(super) fn leads_to_brick(&self, from: Point, way: Way) -> bool {
        // Longer than the field from corner to corner.
        const LONG: i32 = 1100 * UNIT;
        let obstacles = Obstacles { bricks: &self.bricks, paddle: None, ground: false };
        let (mut from, mut way) = (from, way);
        for _ in 0..2 {
            let Some(meeting) = sweep::first(from, way.go(LONG), LONG, obstacles) else {
                return false;
            };
            if let Met::Brick(cell) = meeting.what {
                return self.bricks.at(cell).is_some_and(|brick| brick.material.breaks());
            }
            from = meeting.at;
            way = way.off(meeting.upright);
        }
        false
    }

    /// Does what a hit of `ball` does to `brick` at `cell`, which breaks.
    fn hit(&mut self, ball: u32, cell: Cell, brick: Brick, events: &mut Vec<Event>) {
        self.unhit = 0;
        if self.bricks.hit(cell) != Hit::Broke {
            events.push(Event::Cracked { ball, cell });
            return;
        }
        self.broken = self.broken.saturating_add(1);
        events.push(Event::Broke { ball, cell, brick, points: BRICK_POINTS });
        self.add(BRICK_POINTS, events);
        let free = self.capsules.len() + self.waiting.len() < MOST_CAPSULES;
        if brick.material == Material::MossyStone
            || free && capsule::is_in(brick.material, &mut self.random)
        {
            self.capsule_from(cell);
        }
        self.loosen(events);
    }

    /// Lets everything fall that holds on to nothing.
    fn loosen(&mut self, events: &mut Vec<Event>) {
        let loose = self.bricks.loose();
        if loose.is_empty() {
            return;
        }
        let mut bricks = Vec::new();
        for cell in loose.iter() {
            let Some(brick) = self.bricks.take(cell) else { continue };
            bricks.push((cell, brick));
            if capsule::is_in(brick.material, &mut self.random) {
                self.capsule_from(cell);
            }
        }
        let (count, points) = (bricks.len() as u32, fall::points(bricks.len()));
        let number = self.number();
        self.falls.push(Fall::new(number, bricks));
        self.fallen = self.fallen.saturating_add(count);
        self.largest_fall = self.largest_fall.max(count);
        events.push(Event::Loose { fall: number, bricks: count, points });
        self.add(points, events);
    }

    /// Lets a capsule come from where the brick at `cell` was, once it may.
    fn capsule_from(&mut self, cell: Cell) {
        let at = middle(cell);
        let life = self.lives < self.most_lives();
        let power = Power::draw(&mut self.random, life);
        let number = self.number();
        self.waiting.push(Capsule { number, power, was: at, at });
    }

    /// Ends a wall that has no brick left to break.
    fn clear(&mut self, events: &mut Vec<Event>) {
        self.capsules.clear();
        self.waiting.clear();
        self.end_powers();
        let points =
            LEVEL_POINTS * u32::from(self.level.max(1)) + LIFE_POINTS * u32::from(self.lives);
        events.push(Event::Cleared { points });
        self.add(points, events);
        let journey = matches!(self.choice, Choice::Journey { .. });
        if journey && self.level < levels::COUNT {
            self.stage = Stage::Cleared;
        } else {
            self.over(if journey { Ending::JourneyDone } else { Ending::WallCleared }, events);
        }
    }

    fn lose_life(&mut self, events: &mut Vec<Event>) {
        self.lives -= 1;
        events.push(Event::LostLife { left: self.lives });
        self.end_powers();
        if self.lives == 0 {
            self.over(Ending::NoLives, events);
        } else {
            self.new_ball();
        }
    }

    fn over(&mut self, ending: Ending, events: &mut Vec<Event>) {
        self.stage = Stage::Over(ending);
        events.push(Event::Ended(ending));
    }

    /// Whether a kept game is one that can be played: a file may have been
    /// edited.
    fn sound(&self) -> bool {
        let stands = |cell: Cell| {
            self.bricks.at(cell).is_none_or(|brick| self.wall.brick(cell) == Some(brick.material))
        };
        let falling: usize = self.falls.iter().map(|fall| fall.bricks.len()).sum();
        let left = self.bricks.left();
        let journey = matches!(self.choice, Choice::Journey { .. });
        let own = matches!(self.choice, Choice::Wall { .. });
        faults(&self.wall).is_empty()
            && if own { self.level == 0 } else { (1..=levels::COUNT).contains(&self.level) }
            && (0..CELLS).map(Cell::at).all(stands)
            && self.bricks.loose().is_empty()
            && falling <= CELLS
            && self.falls.iter().all(Fall::is_sound)
            && self.balls.len() <= MOST_BALLS
            && self.balls.iter().all(Ball::is_in_field)
            && self.paddle.is_sound()
            && (self.paddle.helped, self.paddle.wide)
                == (self.help.wide_paddle, self.lasting.has(Power::Wide))
            && self.capsules.len() <= MOST_CAPSULES
            && self.waiting.len() <= CELLS
            && self.capsules.iter().chain(&self.waiting).all(Capsule::is_sound)
            && self.lasting.is_sound()
            && match self.stage {
                Stage::Play => left > 0 && !self.balls.is_empty() && self.lives > 0,
                Stage::Cleared => left == 0 && journey && self.level < levels::COUNT,
                Stage::Over(Ending::NoLives) => left > 0 && self.lives == 0,
                Stage::Over(Ending::WallCleared) => left == 0 && !journey,
                Stage::Over(Ending::JourneyDone) => left == 0 && journey,
            }
            && self.score_before <= self.score
            && self.help == self.help.within_bounds()
            && self.lives <= self.most_lives()
            && (self.helped || !self.help.is_help())
    }
}

/// Turns a ball that has gone round for too long a little at each bounce:
/// flatter up to the flattest way there is, and then steeper again.
fn out_of_circle(ball: &mut Ball) {
    let by = |flattens: bool| if flattens { OUT_OF_CIRCLE } else { -OUT_OF_CIRCLE };
    if let Some(way) = ball.way.flatter(by(ball.flattens)) {
        ball.way = way;
        return;
    }
    ball.flattens = !ball.flattens;
    ball.way = ball.way.flatter(by(ball.flattens)).unwrap_or(ball.way);
}

impl Serialize for Game {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Game::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Game {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Game, D::Error> {
        let game = Game::deserialize(deserializer)?;
        if game.sound() { Ok(game) } else { Err(D::Error::custom("not a game of Rubble Rebound")) }
    }
}
