//! What happens in the game, with no window, clock or picture in it.
//!
//! A [`Game`] goes by steps of one length. The same seed and the same input
//! give the same game on every computer, because every number is whole and all
//! chance comes from the game's own [`Random`]. So a test plays a thousand
//! games, a kept game goes on as it would have, and a fault happens twice.

use std::sync::LazyLock;

use dukui::Random;
use serde::{Deserialize, Serialize};

/// The steps of a second.
pub const STEPS: u32 = 240;
/// The size of the sky, in units of its own.
pub const WIDTH: i32 = 6400;
pub const HEIGHT: i32 = 4800;
/// How far down the ground is, and the ship.
pub const GROUND: i32 = 4450;
pub const SHIP_Y: i32 = 3960;
/// The radii of the comets. A small one is harder to hit and counts for more.
pub const LARGE: i32 = 270;
const SMALL: i32 = 170;

const SHIPS: u32 = 3;
/// Half of the ship's width, and how far it goes in a step.
const SHIP_HALF: i32 = 240;
const SHIP_SPEED: i32 = 17;
/// How far a shot rises in a step, and the steps from one to the next.
const SHOT_SPEED: i32 = 31;
const RELOAD: u32 = 56;

/// One stage of `stages.toml`, which says what each number is.
#[derive(Clone, Copy, Deserialize)]
pub struct Stage {
    pub comets: u32,
    pub speed: i32,
    pub gap: u32,
}

#[derive(Deserialize)]
struct Level {
    stage: Vec<Stage>,
}

/// The file is built into the game, and the tests read it too: a mistake in it
/// never reaches a player.
static STAGES: LazyLock<Vec<Stage>> = LazyLock::new(|| {
    let level: Level = toml::from_str(include_str!("../stages.toml")).expect("stages.toml reads");
    level.stage
});

/// The stage `number`, from 1. Past the last of the file each is faster than
/// the one before, so every game ends.
pub fn stage(number: u32) -> Stage {
    let last = STAGES.len() as u32;
    let stage = STAGES[number.clamp(1, last) as usize - 1];
    Stage {
        speed: stage.speed + number.saturating_sub(last) as i32,
        ..stage
    }
}

/// What the person does in a step.
#[derive(Clone, Copy, Default)]
pub struct Input {
    pub left: bool,
    pub right: bool,
    pub fire: bool,
}

/// What happened in a step, so that nobody has to look for what changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A shot hit this comet.
    Broke(Comet),
    /// A comet landed and cost a ship, and this one went with it.
    Lost(Comet),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comet {
    pub x: i32,
    pub y: i32,
    pub radius: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub x: i32,
    pub y: i32,
}

/// A whole game. What comes next follows from it and from the input alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// What it was begun with, which tells it from every other game.
    pub seed: u64,
    random: Random,
    pub ship_x: i32,
    /// The ships left. The game is over when there is none.
    pub ships: u32,
    pub score: u32,
    /// From 1.
    pub stage: u32,
    /// The comets broken in this stage.
    broken: u32,
    pub comets: Vec<Comet>,
    pub shots: Vec<Shot>,
    /// The steps until the ship can fire again, and until the next comet.
    reload: u32,
    wait: u32,
}

impl Game {
    pub fn new(seed: u64) -> Game {
        Game {
            seed,
            random: Random::from_seed(seed),
            ship_x: WIDTH / 2,
            ships: SHIPS,
            score: 0,
            stage: 1,
            broken: 0,
            comets: Vec::new(),
            shots: Vec::new(),
            reload: 0,
            wait: STEPS / 2,
        }
    }

    pub fn is_over(&self) -> bool {
        self.ships == 0
    }

    /// One step of the world.
    pub fn step(&mut self, input: Input) -> Vec<Event> {
        let mut events = Vec::new();
        if !self.is_over() {
            self.fly(input);
            self.fall();
            self.hit(&mut events);
            self.land(&mut events);
        }
        events
    }

    /// Moves the ship and its shots, and fires when asked.
    fn fly(&mut self, input: Input) {
        let way = i32::from(input.right) - i32::from(input.left);
        self.ship_x = (self.ship_x + way * SHIP_SPEED).clamp(SHIP_HALF, WIDTH - SHIP_HALF);
        for shot in &mut self.shots {
            shot.y -= SHOT_SPEED;
        }
        self.shots.retain(|shot| shot.y > 0);
        self.reload = self.reload.saturating_sub(1);
        if input.fire && self.reload == 0 {
            self.reload = RELOAD;
            self.shots.push(Shot {
                x: self.ship_x,
                y: SHIP_Y - 300,
            });
        }
    }

    /// Moves the comets, and sends the next one when it is time.
    fn fall(&mut self) {
        let stage = stage(self.stage);
        for comet in &mut self.comets {
            comet.y += stage.speed;
        }
        self.wait = self.wait.saturating_sub(1);
        if self.wait == 0 {
            self.wait = stage.gap * STEPS / 1000;
            let small = self.random.below(3) == 0;
            let radius = if small { SMALL } else { LARGE };
            let x = radius + self.random.below((WIDTH - 2 * radius) as u32) as i32;
            self.comets.push(Comet {
                x,
                y: -radius,
                radius,
            });
        }
    }

    /// Breaks each comet that a shot has reached, and the shot with it.
    fn hit(&mut self, events: &mut Vec<Event>) {
        self.shots.retain(|shot| {
            let reached = self.comets.iter().position(|comet| {
                (shot.x - comet.x).abs() <= comet.radius && (shot.y - comet.y).abs() <= comet.radius
            });
            let Some(at) = reached else { return true };
            let comet = self.comets.remove(at);
            self.score += if comet.radius == SMALL { 30 } else { 10 };
            self.broken += 1;
            if self.broken >= stage(self.stage).comets {
                (self.stage, self.broken) = (self.stage + 1, 0);
            }
            events.push(Event::Broke(comet));
            false
        });
    }

    /// A comet on the ground costs a ship. The sky is cleared with it, so that
    /// one mistake doesn't cost two.
    fn land(&mut self, events: &mut Vec<Event>) {
        let landed = |comet: &Comet| comet.y + comet.radius >= GROUND;
        if self.comets.iter().any(landed) {
            self.ships -= 1;
            self.wait = STEPS * 3 / 2;
            self.shots.clear();
            events.extend(self.comets.drain(..).map(Event::Lost));
        }
    }
}
