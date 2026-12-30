// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is seen beside what the rules know: the trail behind a ball,
//! splinters, dust, and the words over a fall. How loose bricks turn is in
//! [`super::loose`].
//!
//! None of it touches a game. [`Motion`] has a clock that stands while the
//! game is paused, each thing knows when it began on it, and where it is
//! follows from the time since. So what flies stands still with the world.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use dukui::layout::{Point, Vector};

use super::loose::{Dust, landed, on_the_way, time_of};
use crate::draw::{Burst, Cloud, Dice, Flying, Loose, Piece, Splinter, heap, length};
use crate::draw::{middle_of, placed};
use crate::rules::Event;
use crate::rules::field::{HEIGHT, middle};
use crate::rules::seen::{Fall, Seen};
use crate::walls::{Cell, Material};

/// How many places a trail has, and how many steps they are apart: at any
/// speed it is an eighth of a second long.
const TRAIL: usize = 14;
const TRAIL_EVERY: u32 = 2;
/// How long splinters fly, and how long dust and light take to go.
const FLIES: f64 = 0.55;
const SETTLES: f64 = 0.7;
const GLOWS: f64 = 0.25;
/// The splinters of a brick that a ball breaks and of one that bursts, and
/// those in the air at most: the end of a great fall.
const OF_A_HIT: usize = 9;
const OF_A_BURST: usize = 6;
const MOST_SPLINTERS: usize = 160;
/// How long the words over a fall stay.
const SPEAKS: f64 = 1.4;
/// How large the dust of a brick that bursts is at first, and how much it
/// grows.
const DUSTS: (f64, f64) = (13.0, 23.0);

/// A brick in splinters.
struct Shattered {
    began: f64,
    at: Point,
    material: Material,
    /// Whether it burst on the ground or the paddle, and not at a ball.
    fell: bool,
    seed: u64,
}

/// What stands over a fall, or where a capsule was caught.
pub(super) struct Said {
    began: f64,
    pub(super) at: Point,
    /// How many bricks came loose; none for a capsule.
    pub(super) bricks: Option<u32>,
    pub(super) points: u32,
}

/// Everything that moves beside the game.
#[derive(Default)]
pub(super) struct Motion {
    /// The seconds for which the game went on.
    now: f64,
    trails: Vec<(u32, VecDeque<Point>)>,
    shattered: Vec<Shattered>,
    said: Vec<Said>,
    /// The dust of what came loose, and since when.
    dust: Vec<(Dust, f64)>,
    /// The rubble on the ground, and the bricks whose rubble is in the air.
    heap: Vec<Piece>,
    gone: usize,
    late: Vec<(Cell, f64)>,
    steps: u32,
}

/// The parts of a frame that [`Motion`] gives.
pub(super) struct Show {
    pub(super) heap: Vec<Piece>,
    pub(super) loose: Vec<Loose>,
    pub(super) clouds: Vec<Cloud>,
    pub(super) bursts: Vec<Burst>,
    pub(super) splinters: Vec<Splinter>,
    pub(super) balls: Vec<Flying>,
}

impl Motion {
    /// The motion of a game that goes on as `seen`, whose rubble lies there
    /// already.
    pub(super) fn begin(seen: &Seen) -> Motion {
        let mut motion = Motion::default();
        motion.pile(seen);
        motion
    }

    fn pile(&mut self, seen: &Seen) {
        let standing = seen.bricks.iter().flatten().count();
        let falling: usize = seen.falls.iter().map(|fall| fall.bricks.len()).sum();
        self.heap = heap(&seen.gone, standing + falling + seen.gone.len());
        self.gone = seen.gone.len();
    }

    /// Takes a step that led from the game as `before` to the one as `seen`.
    pub(super) fn step(&mut self, before: &Seen, seen: &Seen) {
        for (brick, at) in landed(&before.falls, &seen.falls) {
            self.shatter(at, brick.material, true);
        }
        self.steps = self.steps.wrapping_add(1);
        self.trails.retain(|(number, _)| seen.balls.iter().any(|ball| ball.number == *number));
        for ball in &seen.balls {
            let known = self.trails.iter().position(|(number, _)| *number == ball.number);
            let at = known.unwrap_or_else(|| {
                self.trails.push((ball.number, VecDeque::with_capacity(TRAIL + 1)));
                self.trails.len() - 1
            });
            let trail = &mut self.trails[at].1;
            if ball.rests {
                trail.clear();
            } else if self.steps.is_multiple_of(TRAIL_EVERY) {
                trail.push_front(placed(ball.was));
                trail.truncate(TRAIL);
            }
        }
        if seen.gone.len() != self.gone {
            self.pile(seen);
        }
    }

    /// Takes what happened in a step.
    pub(super) fn hear(&mut self, event: &Event) {
        match *event {
            Event::Broke { cell, brick, .. } => {
                self.late.push((cell, self.now));
                self.shatter(placed(middle(cell)), brick.material, false);
            }
            Event::Caught { at, points, .. } => {
                self.said.push(Said { began: self.now, at: placed(at), bricks: None, points });
            }
            _ => {}
        }
    }

    /// Takes a piece of the wall that came loose and is worth `points`; it
    /// may be on its way already in a game that goes on.
    pub(super) fn loosened(&mut self, fall: &Fall, bricks: u32, points: u32) {
        let began = self.now - time_of(length(fall.down));
        self.dust.push((Dust::of(fall), began));
        let at = middle_of(&fall.bricks);
        self.said.push(Said { began, at, bricks: Some(bricks), points });
    }

    fn shatter(&mut self, at: Point, material: Material, fell: bool) {
        let seed = self.shattered.last().map_or(1, |last| last.seed.wrapping_add(1));
        self.shattered.push(Shattered { began: self.now, at, material, fell, seed });
    }

    /// Lets `seconds` go by, and forgets what is over then.
    pub(super) fn pass(&mut self, seconds: f64) {
        self.now += seconds;
        let since = |began: f64| self.now - began;
        self.shattered.retain(|one| since(one.began) < SETTLES);
        self.said.retain(|one| since(one.began) < SPEAKS);
        self.dust.retain(|one| !Dust::is_gone(since(one.1)));
        self.late.retain(|one| since(one.1) < FLIES);
    }

    /// Whether a brick is in splinters.
    #[cfg(test)]
    pub(super) fn is_shattering(&self) -> bool {
        !self.shattered.is_empty()
    }

    /// Whether something still moves that no step moves.
    pub(super) fn goes_on(&self) -> bool {
        let is_over = self.shattered.is_empty() && self.said.is_empty();
        !(is_over && self.dust.is_empty() && self.late.is_empty())
    }

    /// The words that stand now, and how far each is on its way, from 0 to 1.
    pub(super) fn said(&self) -> impl Iterator<Item = (&Said, f64)> {
        self.said.iter().map(|said| (said, (self.now - said.began) / SPEAKS))
    }

    /// What a frame shows of `seen`, `part` of the way from the last step to
    /// the next. Calm leaves out what flies about and what turns.
    pub(super) fn show(&self, seen: &Seen, part: f64, calm: bool) -> Show {
        let is_down = |piece: &&Piece| calm || self.late.iter().all(|late| late.0 != piece.cell);
        let loose = seen.falls.iter().flat_map(|fall| on_the_way(fall, part, calm));
        let mut show = Show {
            heap: self.heap.iter().filter(is_down).copied().collect(),
            loose: loose.collect(),
            clouds: Vec::new(),
            bursts: Vec::new(),
            splinters: Vec::new(),
            balls: self.balls(seen, part),
        };
        if !calm {
            let dust = self.dust.iter().flat_map(|(dust, began)| dust.clouds(self.now - began));
            show.clouds.extend(dust);
            for one in &self.shattered {
                one.burst(self.now - one.began, &mut show);
            }
        }
        show
    }

    fn balls(&self, seen: &Seen, part: f64) -> Vec<Flying> {
        let trail = |number: u32| {
            let trail = self.trails.iter().find(|trail| trail.0 == number);
            trail.map_or(Vec::new(), |(_, places)| places.iter().copied().collect())
        };
        let ball = |ball: &crate::rules::seen::Ball| Flying {
            at: between(placed(ball.was), placed(ball.at), part),
            trail: trail(ball.number),
        };
        seen.balls.iter().map(ball).collect()
    }
}

/// The place `part` of the way from `was` to `at`.
pub(super) fn between(was: Point, at: Point, part: f64) -> Point {
    Point::new(was.x + (at.x - was.x) * part, was.y + (at.y - was.y) * part)
}

impl Shattered {
    /// Adds what is seen of it after `time`.
    fn burst(&self, time: f64, show: &mut Show) {
        let Shattered { at, material, fell, seed, .. } = *self;
        let of = if fell { SETTLES } else { GLOWS };
        if time < of {
            let part = time / of;
            let faded = (1.0 - part) as f32;
            if fell {
                let (first, grows) = DUSTS;
                show.clouds.push(Cloud { at, size: first + grows * part, faded });
            } else {
                show.bursts.push(Burst { at, material, faded });
            }
        }
        let count = if fell { OF_A_BURST } else { OF_A_HIT };
        if time >= FLIES || show.splinters.len() + count > MOST_SPLINTERS {
            return;
        }
        let mut dice = Dice::new(seed);
        for shape in 0..count {
            let (angle, fast) = (dice.part() * TAU, 60.0 + dice.part() * 150.0);
            // Those of a burst go up from the ground.
            let up = if fell { -(angle.sin().abs()) } else { angle.sin() };
            let turn = angle + time * (dice.part() - 0.5) * 14.0;
            let down = (up * fast + 340.0 * time) * time;
            let at = at + Vector::new(angle.cos() * fast * time, down);
            // Whole at first, and gone when its flight ends.
            let faded = ((FLIES - time) / FLIES * 2.0).min(1.0) as f32;
            if at.y < f64::from(HEIGHT) {
                show.splinters.push(Splinter { at, material, shape, turn, faded });
            }
        }
    }
}
