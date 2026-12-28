// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of Zenith Zappers: stages and rounds, firing, lives, score,
//! capsules and their timers, the formation's dives, the Seed's split, the
//! Prism's crack and the boss fights.
//!
//! [`Game`] owns a [`World`] and, in a boss stage, a [`Boss`], and moves
//! them one step of [`STEPS_PER_SECOND`] at a time. [`Game::step`] takes the
//! [`Input`] of the step and returns what happened as [`Event`]s, so the
//! window can tell the screen reader and, later, play a sound for each.
//! Everything that decides a hit, a drop or a dive uses whole numbers and
//! the game's seeded random numbers, so a seed replays a game exactly.
//!
//! A game is in one of four phases: the stage's card, which waits two
//! seconds; play; the stage cleared, which waits for [`Game::next_stage`]
//! so the window can show the closing card; and over. When a rule seems
//! wrong, the tests at the bottom of this file say what each one is,
//! `world.rs` holds the hits, `flight.rs` the paths and `bosses.rs` the
//! attacks.
//!
//! ```
//! use game_kit::random::Random;
//! use zappers::game::{Event, Game, Input, Phase, Speed};
//!
//! let mut game = Game::new(Speed::Normal, 1, Random::seeded(7));
//! let input = Input { fire: true, ..Input::default() };
//! let mut fired = 0;
//! for _ in 0..2_000 {
//!     for event in game.step(&input) {
//!         if event == Event::Fired {
//!             fired += 1;
//!         }
//!     }
//!     if game.phase() == Phase::Cleared {
//!         game.next_stage();
//!     }
//! }
//! assert!(fired > 0);
//! ```

use std::num::NonZeroU32;

use game_kit::random::Random;
use serde::{Deserialize, Serialize};

use crate::bosses::{self, Boss, Spawn, Strike};
use crate::flight::{Dive, ENTRY_SPEED, HOME_SPEED, Route, Volley, Walk};
use crate::stages::{self, Stage, slot_position};
use crate::world::{
    Bolt, Capsule, Drone, FAN_ANGLE, Kind, MOST_LEAN, MOST_STEP, Mode, Place, Power, SHIP_Y,
    STEPS_PER_SECOND, Ship, Shot, UNIT, World, per_step, signed_lean, sine16,
};

/// How many lives a game starts with.
pub const START_LIVES: u32 = 3;
/// The most lives a player holds.
pub const MOST_LIVES: u32 = 5;
/// The score at which the first extra life comes.
pub const FIRST_EXTRA_LIFE: u32 = 15_000;
/// The score between the later extra lives.
pub const EXTRA_LIFE_EVERY: u32 = 40_000;
/// The points for each capsule caught.
pub const POINTS_PER_CAPSULE: u32 = 50;
/// The points for clearing a stage with no life lost in it. A boss beaten
/// with no life lost pays [`bosses::FLAWLESS_POINTS`] besides.
pub const FLAWLESS_BONUS: u32 = 500;
/// How long a stage's card shows, in steps: two seconds.
pub const CARD_STEPS: u32 = 2 * STEPS_PER_SECOND;
/// How long the ship is out after a lost life, in steps: 1.5 seconds.
pub const RETURN_STEPS: u32 = 3 * STEPS_PER_SECOND / 2;
/// How long the ship is protected after it returns, in steps: 2 seconds.
pub const PROTECTION_STEPS: u32 = 2 * STEPS_PER_SECOND;
/// The steps between two volleys: 0.15 seconds.
pub const FIRE_STEPS: u32 = 36;
/// The steps between two volleys while Rapid works: 0.09 seconds, which is
/// 21.6 steps of the 240 a second, rounded up so that Rapid is never
/// faster than the design says.
pub const RAPID_FIRE_STEPS: u32 = 22;
/// How many volleys may be in the air at once.
pub const MOST_VOLLEYS: usize = 2;
/// How many volleys may be in the air at once while Rapid works.
pub const MOST_RAPID_VOLLEYS: usize = 4;
/// How long a Twin capsule works, in steps.
pub const TWIN_STEPS: u32 = 20 * STEPS_PER_SECOND;
/// How long a Fan capsule works, in steps.
pub const FAN_STEPS: u32 = 15 * STEPS_PER_SECOND;
/// How long a Rapid capsule works, in steps.
pub const RAPID_STEPS: u32 = 20 * STEPS_PER_SECOND;
/// The most capsules falling at once.
pub const MOST_FALLING: usize = 2;
/// A diving drone downed leaves a capsule 1 time in this many.
const DROP_ONE_IN: NonZeroU32 = NonZeroU32::new(8).unwrap();
/// A Prism downed leaves a capsule 1 time in this many.
const PRISM_DROP_ONE_IN: NonZeroU32 = NonZeroU32::new(3).unwrap();
/// The ship's top speed on the keys, in units a second.
pub const KEY_SPEED: i32 = 360;
/// How long the keys take to bring the ship to top speed, in steps: an
/// eighth of a second.
pub const KEY_RAMP_STEPS: i32 = STEPS_PER_SECOND as i32 / 8;
/// The share of the top speed that Shift leaves, as a percentage.
pub const SLOW_PERCENT: i32 = 40;
/// Where the nose of a bolt starts, in units from the top of the field.
const MUZZLE_Y: i32 = SHIP_Y - 18;
/// The units either side of the ship's middle that a Twin's bolts start.
const TWIN_OFFSET: i32 = 5;
/// How far the formation sways to each side, in units.
pub const SWAY_AMPLITUDE: i32 = 18;
/// How long a sway from one side to the other and back takes, in steps.
const SWAY_STEPS: i32 = 6 * STEPS_PER_SECOND as i32;
/// The steps between the starts of two entry waves.
const WAVE_STEPS: u32 = 600;
/// The steps between two drones of a wave.
const FOLLOW_STEPS: u32 = 24;
/// The steps from the start of a stage to its first entry wave.
const FIRST_WAVE_STEPS: u32 = 60;
/// How much of 100 more the drones' speeds and shots grow by each round
/// step.
const ROUND_PERCENT: i32 = 8;
/// How many percent shorter each round step makes the time between dives.
const ROUND_GAP_PERCENT: u32 = 10;
/// The stage the dives' timing and number stop growing at.
const LAST_HAND_STAGE: u32 = 20;

/// How hard the drones press, as the menu offers it.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    /// Enemy shots at 200 units a second, a dive every 3.4 seconds at
    /// stage 1 and 1.8 at stage 20, 3 divers at most.
    Relaxed,
    /// Enemy shots at 260 units a second, a dive every 2.4 seconds at
    /// stage 1 and 1.2 at stage 20, 4 divers at most.
    #[default]
    Normal,
    /// Enemy shots at 320 units a second, a dive every 1.8 seconds at
    /// stage 1 and 0.9 at stage 20, 5 divers at most.
    Fast,
}

impl Speed {
    /// The three speeds, slowest first.
    pub const ALL: [Speed; 3] = [Speed::Relaxed, Speed::Normal, Speed::Fast];

    /// The name the menu and the reader use.
    pub fn name(self) -> &'static str {
        match self {
            Speed::Relaxed => "Relaxed",
            Speed::Normal => "Normal",
            Speed::Fast => "Fast",
        }
    }

    /// How fast the drones' shots fly, in units a second.
    pub fn shot_speed(self) -> i32 {
        match self {
            Speed::Relaxed => 200,
            Speed::Normal => 260,
            Speed::Fast => 320,
        }
    }

    /// The time between dives at stage 1 and at stage 20, in tenths of a
    /// second.
    fn dive_gaps(self) -> (u32, u32) {
        match self {
            Speed::Relaxed => (34, 18),
            Speed::Normal => (24, 12),
            Speed::Fast => (18, 9),
        }
    }

    /// How many drones may dive at once at most.
    pub fn most_diving(self) -> u32 {
        match self {
            Speed::Relaxed => 3,
            Speed::Normal => 4,
            Speed::Fast => 5,
        }
    }
}

/// What a game is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// The stage's card shows and the drones wait.
    Card,
    /// The stage is in play.
    Playing,
    /// The stage is cleared; [`Game::next_stage`] goes on.
    Cleared,
    /// The last life was lost.
    Over,
}

/// What the player did in a step.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Input {
    /// The left key is held.
    pub left: bool,
    /// The right key is held.
    pub right: bool,
    /// Shift is held, for slow, fine moves.
    pub slow: bool,
    /// How far the mouse moved across in this step, in 256ths of a unit.
    pub motion: i32,
    /// Space or the mouse button is held.
    pub fire: bool,
}

/// What happened in a step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// The ship fired a volley.
    Fired,
    /// A bolt hit a Prism that did not go down, or a part of a boss that
    /// is not yet gone.
    Hit,
    /// A drone went down.
    Downed {
        /// Which kind it was.
        kind: Kind,
        /// The points it gave.
        points: u32,
    },
    /// The ship caught a capsule.
    Caught(Power),
    /// A Shield took a hit in place of the ship.
    ShieldBroke,
    /// A part of the boss went down.
    PartLost {
        /// Which boss.
        boss: bosses::Kind,
        /// Which part, as an index into [`Boss::parts`].
        part: usize,
    },
    /// The boss was beaten.
    BossBeaten {
        /// The points for the boss, the fight's bonus included.
        points: u32,
    },
    /// The score passed an extra life's.
    ExtraLife,
    /// The ship lost a life.
    LifeLost {
        /// The lives left, which are 0 when the game is over.
        lives: u32,
    },
    /// The stage was cleared.
    StageCleared {
        /// The points for the stage: its accuracy and, when no life was
        /// lost, [`FLAWLESS_BONUS`].
        bonus: u32,
        /// The share of the ship's shots that hit, in thousandths.
        accuracy: u32,
        /// Whether no life was lost in the stage.
        flawless: bool,
    },
    /// The game is over.
    Over,
}

/// A timed effect: how long it still works and how long it lasts whole.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    /// Steps left.
    pub left: u32,
    /// Steps the effect lasts in all.
    pub total: u32,
}

/// A drone waiting for its turn to fly in.
#[derive(Clone, Debug)]
struct Waiting {
    at: u32,
    kind: Kind,
    slot: (usize, usize),
    route: Route,
}

/// One game, from the first stage a player chose to the end.
#[derive(Clone, Debug)]
pub struct Game {
    world: World,
    boss: Option<Boss>,
    random: Random,
    speed: Speed,
    stage: u32,
    phase: Phase,
    score: u32,
    lives: u32,
    next_extra_life: u32,
    card_left: u32,
    clock: u32,
    waiting: Vec<Waiting>,
    drones_at_start: u32,
    sway_steps: Option<i32>,
    dive_countdown: u32,
    ship_out: u32,
    target_x: i32,
    key_velocity: i32,
    fire_cooldown: u32,
    volley_serial: u32,
    twin: u32,
    fan: u32,
    rapid: u32,
    fired: u32,
    hit: u32,
    life_lost_in_stage: bool,
}

impl Game {
    /// A game at `speed` that starts at the stage numbered `first_stage`
    /// (from 1), with the lives and score a game starts with.
    pub fn new(speed: Speed, first_stage: u32, random: Random) -> Game {
        let mut game = Game {
            world: World::default(),
            boss: None,
            random,
            speed,
            stage: first_stage.max(1),
            phase: Phase::Card,
            score: 0,
            lives: START_LIVES,
            next_extra_life: FIRST_EXTRA_LIFE,
            card_left: 0,
            clock: 0,
            waiting: Vec::new(),
            drones_at_start: 0,
            sway_steps: None,
            dive_countdown: 0,
            ship_out: 0,
            target_x: 0,
            key_velocity: 0,
            fire_cooldown: 0,
            volley_serial: 0,
            twin: 0,
            fan: 0,
            rapid: 0,
            fired: 0,
            hit: 0,
            life_lost_in_stage: false,
        };
        game.begin_stage();
        game
    }

    /// Sets the field up for the current stage and shows its card.
    fn begin_stage(&mut self) {
        let step = self.round_step();
        let stage = self.stage_data();
        let ship = self.world.ship;
        self.world = World::default();
        self.world.ship.x = ship.x;
        self.world.ship.before_x = ship.x;
        self.target_x = ship.x;
        self.boss = stage.boss.map(|kind| Boss::new(kind, step));
        self.waiting.clear();
        self.clock = 0;
        self.sway_steps = None;
        self.key_velocity = 0;
        self.fire_cooldown = 0;
        self.fired = 0;
        self.hit = 0;
        self.life_lost_in_stage = false;
        self.ship_out = 0;
        let mut at = FIRST_WAVE_STEPS;
        for wave in &stage.waves {
            for (index, &(row, column)) in wave.slots.iter().enumerate() {
                let Some(kind) = stage.formation[row][column] else { continue };
                let route = Route::enter(wave.path, slot_position(row, column), wave.mirrored);
                let at = at + index as u32 * FOLLOW_STEPS;
                self.waiting.push(Waiting { at, kind, slot: (row, column), route });
            }
            at += WAVE_STEPS;
        }
        self.drones_at_start = stage.drone_count() as u32;
        self.dive_countdown = self.dive_gap();
        self.card_left = CARD_STEPS;
        self.phase = Phase::Card;
    }

    /// The field: the ship, its shots, the drones, the enemy's shots and
    /// the capsules.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The boss, in a boss stage.
    pub fn boss(&self) -> Option<&Boss> {
        self.boss.as_ref()
    }

    /// The stage's number, counting on past 20.
    pub fn stage(&self) -> u32 {
        self.stage
    }

    /// The stage's description from its file.
    pub fn stage_data(&self) -> &'static Stage {
        &stages::all()[(self.stage as usize - 1) % stages::all().len()]
    }

    /// The stage's name, as the strip and the reader say it.
    pub fn stage_name(&self) -> &'static str {
        &self.stage_data().name
    }

    /// How many rounds of 20 stages came before this one, held at 2: the
    /// number of steps harder than the first round the game is.
    pub fn round_step(&self) -> u32 {
        ((self.stage - 1) / 20).min(2)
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

    /// The steps the stage's card still has to show.
    pub fn card_left(&self) -> u32 {
        self.card_left
    }

    /// How many drones the stage has left: those on the field and those
    /// still to fly in.
    pub fn drones_left(&self) -> usize {
        self.world.drones.len() + self.waiting.len()
    }

    /// Whether the ship is out of play after a lost life.
    pub fn is_ship_out(&self) -> bool {
        self.ship_out > 0
    }

    /// Whether the stage is in play, which is when the pointer is held in
    /// the window.
    pub fn is_in_play(&self) -> bool {
        self.phase == Phase::Playing
    }

    /// The share of the ship's shots that hit in this stage, in
    /// thousandths.
    pub fn accuracy(&self) -> u32 {
        (self.hit * 1000).checked_div(self.fired).unwrap_or(0)
    }

    /// Whether no life has been lost in this stage.
    pub fn is_flawless(&self) -> bool {
        !self.life_lost_in_stage
    }

    /// How far the formation sways across at this step, in 256ths of a
    /// unit.
    pub fn sway(&self) -> i32 {
        let Some(steps) = self.sway_steps else { return 0 };
        let angle = i64::from(steps) * 360 * 16 / i64::from(SWAY_STEPS);
        (i64::from(SWAY_AMPLITUDE * UNIT) * sine16(angle as i32) / game_kit::angles::ONE) as i32
    }

    /// The timer of a power with a time, if it works. A Shield has none:
    /// see [`Game::has_shield`].
    pub fn timer(&self, power: Power) -> Option<Timer> {
        let (left, total) = match power {
            Power::Twin => (self.twin, TWIN_STEPS),
            Power::Fan => (self.fan, FAN_STEPS),
            Power::Rapid => (self.rapid, RAPID_STEPS),
            Power::Shield | Power::Life => return None,
        };
        (left > 0).then_some(Timer { left, total })
    }

    /// Whether a Shield waits to take the next hit.
    pub fn has_shield(&self) -> bool {
        self.world.ship.shield
    }

    /// How fast the drones' shots fly at this stage, in units a second.
    pub fn enemy_shot_speed(&self) -> i32 {
        self.speed.shot_speed() * self.round_percent() / 100
    }

    /// The round's rise in the drones' speeds, a percentage of 100.
    fn round_percent(&self) -> i32 {
        100 + ROUND_PERCENT * self.round_step() as i32
    }

    /// The stage number the dives' timing is held to.
    fn level(&self) -> u32 {
        self.stage.min(LAST_HAND_STAGE)
    }

    /// The most drones that dive at once at this stage.
    pub fn most_diving(&self) -> u32 {
        let most = self.speed.most_diving();
        1 + ((most - 1) * (self.level() - 1) * 2 + (LAST_HAND_STAGE - 1))
            / (2 * (LAST_HAND_STAGE - 1))
    }

    /// The steps until the next dive, from what is left of the formation.
    fn dive_gap(&self) -> u32 {
        let (first, last) = self.speed.dive_gaps();
        let level = self.level() - 1;
        let tenths = first * (LAST_HAND_STAGE - 1) - (first - last) * level;
        let steps = tenths * STEPS_PER_SECOND / 10 / (LAST_HAND_STAGE - 1);
        let total = self.drones_at_start.max(1);
        let left = (self.world.drones.len() as u32 + self.waiting.len() as u32).min(total);
        let steps = steps * (50 + 50 * left / total) / 100;
        steps * (100 - ROUND_GAP_PERCENT * self.round_step()) / 100
    }

    /// Goes on to the stage after the one just cleared, keeping the score
    /// and the lives. Does nothing unless the stage is cleared.
    pub fn next_stage(&mut self) {
        if self.phase != Phase::Cleared {
            return;
        }
        self.stage += 1;
        self.begin_stage();
    }

    /// Ends the game where it stands, as leaving to the menu does.
    pub fn end(&mut self) {
        self.phase = Phase::Over;
    }

    /// Runs one step of the rules and returns what happened. A game that
    /// is cleared or over does nothing.
    pub fn step(&mut self, input: &Input) -> Vec<Event> {
        let mut events = Vec::new();
        match self.phase {
            Phase::Cleared | Phase::Over => return events,
            Phase::Card => {
                self.move_ship(*input);
                self.card_left -= 1;
                if self.card_left == 0 {
                    self.phase = Phase::Playing;
                }
                return events;
            }
            Phase::Playing => {}
        }
        self.clock += 1;
        self.run_timers();
        self.move_ship(*input);
        self.fire(*input, &mut events);
        for bolt in &mut self.world.bolts {
            bolt.advance();
        }
        for shot in &mut self.world.shots {
            shot.advance();
        }
        for capsule in &mut self.world.capsules {
            capsule.advance();
        }
        self.launch_drones();
        self.move_drones();
        self.start_dive();
        self.step_boss();
        self.hit_things(&mut events);
        self.world.bolts.retain(|bolt| !bolt.is_gone());
        self.world.shots.retain(|shot| !shot.is_gone());
        self.world.capsules.retain(|capsule| !capsule.is_gone());
        self.settle(&mut events);
        events
    }

    fn run_timers(&mut self) {
        self.twin = self.twin.saturating_sub(1);
        self.fan = self.fan.saturating_sub(1);
        self.rapid = self.rapid.saturating_sub(1);
        self.fire_cooldown = self.fire_cooldown.saturating_sub(1);
        self.world.ship.protection = self.world.ship.protection.saturating_sub(1);
        if self.ship_out > 0 {
            self.ship_out -= 1;
            if self.ship_out == 0 {
                self.world.ship.protection = PROTECTION_STEPS;
            }
        }
        if let Some(steps) = &mut self.sway_steps {
            *steps += 1;
        }
    }

    /// Moves the ship by the keys and the mouse. The keys bring it to its
    /// top speed in an eighth of a second and stop it the moment they come
    /// up; the mouse sets where it is headed, and it gets there at no more
    /// than [`MOST_STEP`] a step.
    fn move_ship(&mut self, input: Input) {
        if self.ship_out > 0 {
            self.world.ship.before_x = self.world.ship.x;
            self.target_x = self.world.ship.x;
            return;
        }
        let direction = i32::from(input.right) - i32::from(input.left);
        let mut top = per_step(KEY_SPEED);
        if input.slow {
            top = top * SLOW_PERCENT / 100;
        }
        if direction == 0 {
            self.key_velocity = 0;
        } else {
            if self.key_velocity.signum() != direction {
                self.key_velocity = 0;
            }
            let ramp = (per_step(KEY_SPEED) + KEY_RAMP_STEPS - 1) / KEY_RAMP_STEPS;
            self.key_velocity = (self.key_velocity + direction * ramp).clamp(-top, top);
        }
        let (least, most) = Ship::reach();
        let wanted = self.target_x.saturating_add(self.key_velocity).saturating_add(input.motion);
        self.target_x = wanted.clamp(least, most);
        let ship = &mut self.world.ship;
        let to = ship.x + (self.target_x - ship.x).clamp(-MOST_STEP, MOST_STEP);
        ship.move_to(to);
    }

    /// Fires a volley when fire is held and the ship may: no more than
    /// two volleys in the air (four with Rapid) and one every 0.15 seconds
    /// (0.09 with Rapid).
    fn fire(&mut self, input: Input, events: &mut Vec<Event>) {
        if !input.fire || self.ship_out > 0 || self.fire_cooldown > 0 {
            return;
        }
        let most = if self.rapid > 0 { MOST_RAPID_VOLLEYS } else { MOST_VOLLEYS };
        let mut volleys: Vec<u32> = self.world.bolts.iter().map(|bolt| bolt.volley).collect();
        volleys.sort_unstable();
        volleys.dedup();
        if volleys.len() >= most {
            return;
        }
        self.volley_serial += 1;
        let (x, y) = (self.world.ship.x, MUZZLE_Y * UNIT);
        let serial = self.volley_serial;
        if self.twin > 0 {
            for side in [-TWIN_OFFSET, TWIN_OFFSET] {
                self.world.bolts.push(Bolt::fired(x + side * UNIT, y, 0, serial));
            }
        } else if self.fan > 0 {
            for degrees in [-FAN_ANGLE, 0, FAN_ANGLE] {
                self.world.bolts.push(Bolt::fired(x, y, degrees, serial));
            }
        } else {
            self.world.bolts.push(Bolt::fired(x, y, 0, serial));
        }
        let count = self.world.bolts.iter().filter(|bolt| bolt.volley == serial).count();
        self.fired += count as u32;
        self.fire_cooldown = if self.rapid > 0 { RAPID_FIRE_STEPS } else { FIRE_STEPS };
        events.push(Event::Fired);
    }

    /// Sends in the drones whose turn has come.
    fn launch_drones(&mut self) {
        let percent = self.round_percent();
        while self.waiting.first().is_some_and(|next| next.at <= self.clock) {
            let next = self.waiting.remove(0);
            let (x, y) = next.route.points()[0];
            self.world.drones.push(Drone {
                kind: next.kind,
                place: Place::at(x, y),
                hits_left: next.kind.hits(),
                slot: Some(next.slot),
                mode: Mode::Entering(Walk::new(next.route, ENTRY_SPEED, percent)),
            });
        }
    }

    /// Moves every drone along its path, its dive or its place.
    fn move_drones(&mut self) {
        let sway = self.sway();
        let ship = (self.world.ship.x, self.world.ship.y());
        let shot_speed = self.enemy_shot_speed();
        let mut volleys = Vec::new();
        let percent = self.round_percent();
        for drone in &mut self.world.drones {
            match &mut drone.mode {
                Mode::Entering(walk) | Mode::Returning(walk) => {
                    let arrived = walk.advance();
                    let (x, y) = walk.position();
                    drone.place.move_to(x + sway, y);
                    if arrived {
                        drone.mode = Mode::Formation;
                    }
                }
                Mode::Formation => {
                    if let Some((row, column)) = drone.slot {
                        let (x, y) = slot_position(row, column);
                        drone.place.move_to(x * UNIT + sway, y * UNIT);
                    }
                }
                Mode::Diving(dive) => {
                    let flown = dive.advance();
                    let (x, y) = dive.position();
                    drone.place.move_to(x, y);
                    if let Some(volley) = flown.fire {
                        volleys.push((drone.place, volley));
                    }
                    if flown.gone {
                        fly_home(drone, sway, percent);
                    }
                }
            }
        }
        self.world.drones.retain(|drone| drone.hits_left > 0);
        for (place, volley) in volleys {
            self.drone_fires(place, volley, ship, shot_speed);
        }
        if self.sway_steps.is_none()
            && self.waiting.is_empty()
            && self.boss.is_none()
            && !self.world.drones.is_empty()
            && !self.world.drones.iter().any(|drone| matches!(drone.mode, Mode::Entering(_)))
        {
            self.sway_steps = Some(0);
        }
    }

    /// Fires a diving drone's volley at the ship, as long as the drone is
    /// well above it.
    fn drone_fires(&mut self, from: Place, volley: Volley, ship: (i32, i32), speed: i32) {
        if from.y > ship.1 - 60 * UNIT {
            return;
        }
        let aim = signed_lean(ship.0 - from.x, ship.1 - from.y);
        let angles: &[i32] = match volley {
            Volley::One => &[0],
            Volley::Fan => &[-FAN_ANGLE, 0, FAN_ANGLE],
        };
        for turn in angles {
            let degrees = (aim + turn).clamp(-MOST_LEAN, MOST_LEAN);
            self.world.shots.push(Shot::at_angle(from.x, from.y, degrees, speed));
        }
    }

    /// Starts a dive when the time has come and the formation has a drone
    /// to send.
    fn start_dive(&mut self) {
        if self.ship_out > 0 || !self.waiting.is_empty() || self.boss.is_some() {
            return;
        }
        self.dive_countdown = self.dive_countdown.saturating_sub(1);
        if self.dive_countdown > 0 {
            return;
        }
        let diving = self.world.drones.iter().filter(|drone| drone.is_diving()).count() as u32;
        let ready: Vec<usize> = (0..self.world.drones.len())
            .filter(|&index| matches!(self.world.drones[index].mode, Mode::Formation))
            .collect();
        let Some(choices) =
            NonZeroU32::new(ready.len() as u32).filter(|_| diving < self.most_diving())
        else {
            self.dive_countdown = 1;
            return;
        };
        let index = ready[self.random.below(choices) as usize];
        let ship_x = self.world.ship.x;
        let percent = self.round_percent();
        let drone = &mut self.world.drones[index];
        let side = if drone.place.x < ship_x { -1 } else { 1 };
        let from = (drone.place.x, drone.place.y);
        drone.mode = Mode::Diving(Dive::start(drone.kind, from, ship_x, side, percent));
        self.dive_countdown = self.dive_gap();
    }

    /// Moves the boss and turns what it launched into shots and drones.
    fn step_boss(&mut self) {
        let Some(boss) = &mut self.boss else { return };
        let ship = (self.world.ship.x, self.world.ship.y());
        let spawns = boss.step(ship.0, ship.1, &mut self.random);
        let percent = self.round_percent();
        for spawn in spawns {
            match spawn {
                Spawn::Shot(shot) => self.world.shots.push(shot),
                Spawn::Dart { x, y, side } => {
                    let dive = Dive::start(Kind::Dart, (x, y), ship.0, side, percent);
                    self.world.drones.push(Drone {
                        kind: Kind::Dart,
                        place: Place::at(x, y),
                        hits_left: 1,
                        slot: None,
                        mode: Mode::Diving(dive),
                    });
                }
            }
        }
    }

    /// Settles every hit of the step: bolts on drones and the boss, shots
    /// and drones on the ship, capsules on the ship.
    fn hit_things(&mut self, events: &mut Vec<Event>) {
        let mut spent = vec![false; self.world.bolts.len()];
        for (index, spent) in spent.iter_mut().enumerate() {
            let bolt = self.world.bolts[index];
            let found = self
                .world
                .drones
                .iter()
                .position(|drone| drone.hits_left > 0 && drone.is_hit_by(&bolt));
            if let Some(found) = found {
                *spent = true;
                self.hit += 1;
                self.hurt_drone(found, events);
            } else if let Some(strike) = self.boss.as_mut().and_then(|boss| boss.strike(&bolt)) {
                *spent = true;
                self.strike_boss(strike, events);
            }
        }
        let mut keep = spent.iter().map(|spent| !spent);
        self.world.bolts.retain(|_| keep.next().unwrap_or(true));
        self.world.drones.retain(|drone| drone.hits_left > 0);

        if self.ship_out > 0 {
            return;
        }
        let ship = self.world.ship;
        if let Some(found) = self.world.shots.iter().position(|shot| ship.is_hit_by_shot(shot)) {
            self.world.shots.remove(found);
            self.ship_hit(events);
        }
        let rammed = self.world.drones.iter().position(|drone| ship.is_hit_by_drone(drone));
        if let Some(found) = rammed.filter(|_| self.ship_out == 0 && self.phase == Phase::Playing) {
            self.ram(found, events);
        }
        if self.ship_out == 0 && self.phase == Phase::Playing {
            self.catch_capsules(events);
        }
    }

    /// Takes a hit on the drone at `index` from a bolt.
    fn hurt_drone(&mut self, index: usize, events: &mut Vec<Event>) {
        let drone = &mut self.world.drones[index];
        drone.hits_left -= 1;
        if drone.hits_left > 0 {
            events.push(Event::Hit);
            return;
        }
        let (kind, diving) = (drone.kind, drone.is_diving());
        let place = drone.place;
        let points = if diving { kind.points_diving() } else { kind.points_in_formation() };
        self.award(points, events);
        events.push(Event::Downed { kind, points });
        if kind == Kind::Seed {
            self.split_seed(place);
        }
        let one_in = if kind == Kind::Prism { PRISM_DROP_ONE_IN } else { DROP_ONE_IN };
        if diving || kind == Kind::Prism {
            self.maybe_drop(place.x, place.y, one_in);
        }
    }

    /// Handles a drone that touched the ship's core: the Shield or a life
    /// pays for it, and a Shield takes the drone with it.
    fn ram(&mut self, index: usize, events: &mut Vec<Event>) {
        if self.world.ship.shield {
            self.world.drones.remove(index);
        }
        self.ship_hit(events);
    }

    /// Splits a Seed that went down at `place` into two Darts that dive at
    /// once.
    fn split_seed(&mut self, place: Place) {
        let ship_x = self.world.ship.x;
        let percent = self.round_percent();
        for side in [-1, 1] {
            let dive = Dive::start(Kind::Dart, (place.x, place.y), ship_x, side, percent);
            self.world.drones.push(Drone {
                kind: Kind::Dart,
                place: Place::at(place.x, place.y),
                hits_left: 1,
                slot: None,
                mode: Mode::Diving(dive),
            });
        }
    }

    /// Leaves a capsule at (`x`, `y`) 1 time in `one_in`, when fewer than
    /// [`MOST_FALLING`] fall.
    fn maybe_drop(&mut self, x: i32, y: i32, one_in: NonZeroU32) {
        if self.world.capsules.len() >= MOST_FALLING {
            return;
        }
        if self.random.below(one_in) == 0 {
            self.drop_capsule(x, y);
        }
    }

    /// Leaves a capsule at (`x`, `y`) of a kind the weights pick, never a
    /// Life while the player holds the most lives.
    fn drop_capsule(&mut self, x: i32, y: i32) {
        if self.world.capsules.len() >= MOST_FALLING {
            return;
        }
        let weights = Power::WEIGHTS
            .iter()
            .filter(|(power, _)| *power != Power::Life || self.lives < MOST_LIVES);
        let total: u32 = weights.clone().map(|&(_, weight)| weight).sum();
        let total = NonZeroU32::new(total).expect("Twin is never left out of the weights");
        let mut pick = self.random.below(total);
        for &(power, weight) in weights {
            if pick < weight {
                self.world.capsules.push(Capsule { power, place: Place::at(x, y) });
                return;
            }
            pick -= weight;
        }
    }

    /// Gives the effect of every capsule the ship touches.
    fn catch_capsules(&mut self, events: &mut Vec<Event>) {
        let ship = self.world.ship;
        let (caught, falling): (Vec<Capsule>, Vec<Capsule>) =
            self.world.capsules.iter().partition(|capsule| ship.catches(capsule));
        self.world.capsules = falling;
        for capsule in caught {
            self.award(POINTS_PER_CAPSULE, events);
            self.take_effect(capsule.power);
            events.push(Event::Caught(capsule.power));
        }
    }

    /// Gives the effect of a caught capsule. A second catch of a timed
    /// one starts its time over; Twin and Fan replace each other.
    fn take_effect(&mut self, power: Power) {
        match power {
            Power::Twin => {
                self.twin = TWIN_STEPS;
                self.fan = 0;
            }
            Power::Fan => {
                self.fan = FAN_STEPS;
                self.twin = 0;
            }
            Power::Rapid => self.rapid = RAPID_STEPS,
            Power::Shield => self.world.ship.shield = true,
            Power::Life => self.lives = (self.lives + 1).min(MOST_LIVES),
        }
    }

    /// Lets the boss take a strike of a bolt and scores a lost part.
    fn strike_boss(&mut self, strike: Strike, events: &mut Vec<Event>) {
        let Strike::Part { index, lost } = strike else { return };
        self.hit += 1;
        let Some(boss) = &self.boss else { return };
        if !lost {
            events.push(Event::Hit);
            return;
        }
        let (kind, beaten) = (boss.kind(), boss.is_beaten());
        let place = boss.parts()[index].place;
        self.award(bosses::POINTS_PER_PART, events);
        events.push(Event::PartLost { boss: kind, part: index });
        self.drop_capsule(place.x, place.y);
        if beaten {
            let flawless = if self.life_lost_in_stage { 0 } else { bosses::FLAWLESS_POINTS };
            let points = kind.points() + flawless;
            self.award(points, events);
            events.push(Event::BossBeaten { points });
        }
    }

    /// Takes a hit on the ship: a Shield takes it if there is one,
    /// otherwise a life goes.
    fn ship_hit(&mut self, events: &mut Vec<Event>) {
        if self.world.ship.shield {
            self.world.ship.shield = false;
            events.push(Event::ShieldBroke);
            return;
        }
        self.lives -= 1;
        self.life_lost_in_stage = true;
        events.push(Event::LifeLost { lives: self.lives });
        self.twin = 0;
        self.fan = 0;
        self.rapid = 0;
        self.world.bolts.clear();
        self.world.shots.clear();
        self.send_divers_home();
        if self.lives == 0 {
            self.phase = Phase::Over;
            events.push(Event::Over);
        } else {
            self.ship_out = RETURN_STEPS;
        }
    }

    /// Sends the diving drones back to their places, and drops the Darts
    /// a Seed split into, which have none.
    fn send_divers_home(&mut self) {
        let percent = self.round_percent();
        let sway = self.sway();
        for drone in self.world.drones.iter_mut().filter(|drone| drone.is_diving()) {
            fly_home(drone, sway, percent);
        }
        self.world.drones.retain(|drone| drone.hits_left > 0);
    }

    /// Adds `points` and gives a life at 15,000 and at every 40,000 after.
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

    /// Settles the hits of a step, as the tests drive it.
    #[cfg(test)]
    fn hit_for_test(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        self.hit_things(&mut events);
        self.settle(&mut events);
        events
    }

    /// Ends the stage when nothing is left to shoot.
    fn settle(&mut self, events: &mut Vec<Event>) {
        if self.phase != Phase::Playing {
            return;
        }
        let beaten = self.boss.as_ref().is_some_and(Boss::is_beaten);
        let cleared = match &self.boss {
            Some(_) => beaten,
            None => self.world.drones.is_empty() && self.waiting.is_empty(),
        };
        if !cleared {
            return;
        }
        self.world.drones.clear();
        self.world.shots.clear();
        self.world.bolts.clear();
        self.world.capsules.clear();
        self.world.ship.shield = false;
        let accuracy = self.accuracy();
        let flawless = !self.life_lost_in_stage;
        let bonus = accuracy + if flawless { FLAWLESS_BONUS } else { 0 };
        self.award(bonus, events);
        events.push(Event::StageCleared { bonus, accuracy, flawless });
        self.phase = Phase::Cleared;
    }
}

/// Sends a drone that dived back to its place, flying in from above the
/// field. A Dart a Seed split into, or a boss sent, has no place and is
/// gone: its `hits_left` drops to 0 for the caller to sweep away.
fn fly_home(drone: &mut Drone, sway: i32, percent: i32) {
    let Some((row, column)) = drone.slot else {
        drone.hits_left = 0;
        return;
    };
    let route = Route::home(slot_position(row, column));
    let (x, y) = route.points()[0];
    drone.place.jump_to(x + sway, y);
    drone.mode = Mode::Returning(Walk::new(route, HOME_SPEED, percent));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bosses::{Kind as BossKind, Stance};
    use crate::flight::{self, DART_SPEED, KITE_SPEED, PRISM_SPEED, SEED_SPEED};
    use crate::world::{BOLT, BOLT_SPEED, CAPSULE_SPEED, SHIP_SHAPE, overlap};

    const QUIET: Input = Input { left: false, right: false, slow: false, motion: 0, fire: false };

    fn game_at(stage: u32, speed: Speed, seed: u64) -> Game {
        Game::new(speed, stage, Random::seeded(seed))
    }

    /// A game past its card, with no drone but a spare one that keeps the
    /// stage from ending, and no dive ever starting.
    fn playing(stage: u32) -> Game {
        let mut game = game_at(stage, Speed::Normal, 1);
        for _ in 0..CARD_STEPS {
            game.step(&QUIET);
        }
        assert_eq!(game.phase(), Phase::Playing);
        game.waiting.clear();
        game.world.drones.clear();
        game.dive_countdown = u32::MAX / 2;
        if game.boss.is_none() {
            add(&mut game, Kind::Dart, 372, 184, Mode::Formation, Some((4, 9)));
        }
        game
    }

    fn add(
        game: &mut Game,
        kind: Kind,
        x: i32,
        y: i32,
        mode: Mode,
        slot: Option<(usize, usize)>,
    ) -> usize {
        let (x, y) = match (&mode, slot) {
            (Mode::Formation, Some((row, column))) => slot_position(row, column),
            _ => (x, y),
        };
        game.world.drones.push(Drone {
            kind,
            place: Place::at(x * UNIT, y * UNIT),
            hits_left: kind.hits(),
            slot,
            mode,
        });
        game.world.drones.len() - 1
    }

    fn diving(kind: Kind, x: i32, y: i32) -> Mode {
        Mode::Diving(Dive::start(kind, (x * UNIT, y * UNIT), 210 * UNIT, 1, 100))
    }

    /// A bolt right on the middle of the last drone, which the next step
    /// lets hit it.
    fn shoot(game: &mut Game) -> Vec<Event> {
        let place = game.world.drones[game.world.drones.len() - 1].place;
        game.world.bolts.push(Bolt::fired(place.x, place.y, 0, 99));
        game.step(&QUIET)
    }

    fn run(game: &mut Game, steps: u32, input: Input) -> Vec<Event> {
        (0..steps).flat_map(|_| game.step(&input)).collect()
    }

    fn downed_points(events: &[Event]) -> Vec<u32> {
        events
            .iter()
            .filter_map(
                |event| if let Event::Downed { points, .. } = event { Some(*points) } else { None },
            )
            .collect()
    }

    #[test]
    fn a_game_starts_with_the_stage_card_for_two_seconds_and_three_lives() {
        let mut game = game_at(1, Speed::Normal, 1);
        assert_eq!((game.lives(), game.score(), game.stage()), (3, 0, 1));
        assert_eq!(game.phase(), Phase::Card);
        assert_eq!(game.card_left(), 480);
        assert_eq!(game.stage_name(), "First Light");
        for _ in 0..479 {
            assert!(game.step(&QUIET).is_empty());
            assert_eq!(game.phase(), Phase::Card);
        }
        game.step(&QUIET);
        assert_eq!(game.phase(), Phase::Playing);
        assert!(game.world().drones.is_empty(), "the drones fly in after the card");
        run(&mut game, 200, QUIET);
        assert!(!game.world().drones.is_empty());
    }

    #[test]
    fn a_game_started_after_a_boss_has_three_lives_and_no_score() {
        for stage in [6, 11, 16] {
            let game = game_at(stage, Speed::Fast, 1);
            assert_eq!((game.lives(), game.score(), game.stage()), (3, 0, stage));
            assert!(game.boss().is_none());
        }
        assert_eq!(game_at(11, Speed::Normal, 1).stage_name(), "Pods");
        assert_eq!(game_at(12, Speed::Normal, 1).stage_name(), "Chevron");
        assert_eq!(game_at(10, Speed::Normal, 1).boss().map(Boss::kind), Some(BossKind::Loom));
    }

    #[test]
    fn each_drone_scores_its_points_in_formation_and_double_while_diving() {
        let table = [(Kind::Dart, 30), (Kind::Kite, 60), (Kind::Seed, 90), (Kind::Prism, 120)];
        for (kind, points) in table {
            for dive in [false, true] {
                let mut game = playing(1);
                let mode = if dive { diving(kind, 200, 150) } else { Mode::Formation };
                add(&mut game, kind, 200, 150, mode, if dive { None } else { Some((1, 4)) });
                if kind == Kind::Prism {
                    assert!(shoot(&mut game).contains(&Event::Hit));
                }
                let events = shoot(&mut game);
                let wanted = if dive { 2 * points } else { points };
                assert!(downed_points(&events).contains(&wanted), "{kind:?} diving {dive}");
                assert_eq!(game.score(), wanted);
            }
        }
    }

    #[test]
    fn a_seed_that_goes_down_splits_into_two_darts_that_dive_at_once() {
        let mut game = playing(11);
        add(&mut game, Kind::Seed, 200, 120, Mode::Formation, Some((1, 4)));
        let events = shoot(&mut game);
        assert!(events.contains(&Event::Downed { kind: Kind::Seed, points: 90 }));
        let darts: Vec<&Drone> =
            game.world().drones.iter().filter(|drone| drone.slot.is_none()).collect();
        assert_eq!(darts.len(), 2);
        for dart in &darts {
            assert_eq!(dart.kind, Kind::Dart);
            assert!(dart.is_diving());
        }
        let sides: Vec<bool> = darts.iter().map(|dart| dart.place.x < 200 * UNIT).collect();
        assert_eq!(sides.len(), 2);
        // The two Darts swing out to opposite sides.
        run(&mut game, 60, QUIET);
        let xs: Vec<i32> =
            game.world().drones.iter().filter(|d| d.slot.is_none()).map(|d| d.place.x).collect();
        assert!(xs.iter().any(|&x| x < 200 * UNIT) && xs.iter().any(|&x| x > 200 * UNIT));
        let mut count = 0;
        while game.world().drones.iter().any(|drone| drone.slot.is_none()) {
            run(&mut game, 1, QUIET);
            count += 1;
            assert!(count < 5_000, "the Darts leave the field and do not come back");
        }
        assert_eq!(game.world().drones.len(), 1);
    }

    #[test]
    fn a_seed_split_in_two_downed_darts_scores_each_as_a_diving_dart() {
        let mut game = playing(11);
        add(&mut game, Kind::Seed, 200, 120, Mode::Formation, Some((1, 4)));
        shoot(&mut game);
        let mut total = 0;
        for _ in 0..2 {
            let last = game.world.drones.iter().rposition(|drone| drone.slot.is_none()).unwrap();
            let drone = game.world.drones.remove(last);
            game.world.drones.push(drone);
            total += downed_points(&shoot(&mut game)).iter().sum::<u32>();
        }
        assert_eq!(total, 120);
    }

    #[test]
    fn a_prism_cracks_at_its_first_hit_and_goes_at_its_second() {
        let mut game = playing(6);
        add(&mut game, Kind::Prism, 200, 120, Mode::Formation, Some((0, 4)));
        let events = shoot(&mut game);
        assert_eq!(events, [Event::Hit]);
        assert!(game.world().drones.last().unwrap().is_cracked());
        assert_eq!(game.score(), 0);
        let events = shoot(&mut game);
        assert_eq!(downed_points(&events), [120]);
    }

    #[test]
    fn a_stage_bonus_is_the_accuracy_times_a_thousand_and_five_hundred_for_no_life_lost() {
        let mut game = playing(1);
        game.world.drones.clear();
        add(&mut game, Kind::Dart, 200, 120, Mode::Formation, Some((1, 4)));
        game.fired = 4;
        let events = shoot(&mut game);
        assert!(events.contains(&Event::StageCleared {
            bonus: 250 + 500,
            accuracy: 250,
            flawless: true
        }));
        assert_eq!(game.score(), 30 + 750);
        assert_eq!(game.phase(), Phase::Cleared);
        assert!(game.step(&QUIET).is_empty());
        game.next_stage();
        assert_eq!((game.stage(), game.phase()), (2, Phase::Card));
        assert_eq!(game.score(), 780);
    }

    #[test]
    fn a_stage_with_a_life_lost_gets_the_accuracy_alone() {
        let mut game = playing(1);
        game.world.drones.clear();
        add(&mut game, Kind::Dart, 200, 120, Mode::Formation, Some((1, 4)));
        game.life_lost_in_stage = true;
        game.fired = 2;
        let events = shoot(&mut game);
        assert!(events.contains(&Event::StageCleared {
            bonus: 500,
            accuracy: 500,
            flawless: false
        }));
    }

    #[test]
    fn a_life_is_lost_to_a_shot_on_the_core_and_to_a_drone_that_touches_it() {
        let mut game = playing(1);
        let ship = game.world.ship;
        game.world.shots.push(Shot::at_angle(ship.x, ship.y() - 4 * UNIT, 0, 260));
        let events = game.step(&QUIET);
        assert!(events.contains(&Event::LifeLost { lives: 2 }));
        assert_eq!(game.lives(), 2);
        assert!(game.is_ship_out());

        let mut game = playing(1);
        let ship = game.world.ship;
        add(&mut game, Kind::Kite, ship.x / UNIT, SHIP_Y - 8, Mode::Formation, None);
        let last = game.world.drones.len() - 1;
        game.world.drones[last].place = Place::at(ship.x, ship.y());
        let events = game.step(&QUIET);
        assert!(events.contains(&Event::LifeLost { lives: 2 }));
    }

    #[test]
    fn a_shot_that_passes_beside_the_core_is_a_near_miss() {
        let mut game = playing(1);
        let ship = game.world.ship;
        game.world.shots.push(Shot::at_angle(ship.x + 12 * UNIT, ship.y() - 30 * UNIT, 0, 260));
        let events = run(&mut game, 120, QUIET);
        assert!(!events.iter().any(|event| matches!(event, Event::LifeLost { .. })));
        assert_eq!(game.lives(), 3);
    }

    #[test]
    fn a_lost_life_clears_the_shots_sends_divers_home_and_brings_the_ship_back_protected() {
        let mut game = playing(1);
        let ship = game.world.ship;
        add(&mut game, Kind::Dart, 100, 200, diving(Kind::Dart, 100, 200), Some((2, 2)));
        game.world.shots.push(Shot::at_angle(300 * UNIT, 100 * UNIT, 0, 260));
        game.world.bolts.push(Bolt::fired(50 * UNIT, 300 * UNIT, 0, 5));
        game.twin = 100;
        game.world.shots.push(Shot::at_angle(ship.x, ship.y(), 0, 260));
        game.step(&QUIET);
        assert!(game.world.shots.is_empty() && game.world.bolts.is_empty());
        assert!(game.world.drones.iter().all(|drone| !drone.is_diving()));
        assert!(game.world.drones.iter().any(|drone| matches!(drone.mode, Mode::Returning(_))));
        assert_eq!(game.timer(Power::Twin), None);
        let fire = Input { fire: true, ..QUIET };
        for _ in 0..RETURN_STEPS - 1 {
            game.step(&fire);
            assert!(game.is_ship_out());
            assert!(game.world.bolts.is_empty(), "no firing while the ship is out");
        }
        game.step(&fire);
        assert!(!game.is_ship_out());
        assert_eq!(game.world.ship.protection, PROTECTION_STEPS);
        game.world.shots.push(Shot::at_angle(game.world.ship.x, game.world.ship.y(), 0, 260));
        let events = game.step(&QUIET);
        assert!(!events.iter().any(|event| matches!(event, Event::LifeLost { .. })), "protected");
        assert_eq!(game.lives(), 2);
        for _ in 0..PROTECTION_STEPS {
            game.step(&QUIET);
        }
        assert!(!game.world.ship.is_protected());
        game.world.shots.push(Shot::at_angle(game.world.ship.x, game.world.ship.y(), 0, 260));
        assert!(game.step(&QUIET).contains(&Event::LifeLost { lives: 1 }));
    }

    #[test]
    fn the_game_is_over_when_the_last_life_goes() {
        let mut game = playing(1);
        game.lives = 1;
        let ship = game.world.ship;
        game.world.shots.push(Shot::at_angle(ship.x, ship.y(), 0, 260));
        let events = game.step(&QUIET);
        assert_eq!(&events[..], [Event::LifeLost { lives: 0 }, Event::Over]);
        assert_eq!(game.phase(), Phase::Over);
        assert!(game.step(&QUIET).is_empty());
        game.next_stage();
        assert_eq!(game.phase(), Phase::Over);
    }

    #[test]
    fn an_extra_life_comes_at_15000_and_every_40000_after_with_five_at_most() {
        let mut game = playing(1);
        let mut events = Vec::new();
        game.award(14_990, &mut events);
        assert_eq!((game.lives(), events.len()), (3, 0));
        game.award(10, &mut events);
        assert_eq!((game.lives(), events.as_slice()), (4, &[Event::ExtraLife][..]));
        game.award(39_990, &mut events);
        assert_eq!(game.lives(), 4);
        game.award(10, &mut events);
        assert_eq!(game.lives(), 5);
        game.award(40_000, &mut events);
        assert_eq!(game.lives(), 5, "five at most");
        assert_eq!(game.next_extra_life, 135_000);
        game.lives = 3;
        game.award(40_000, &mut events);
        assert_eq!(game.lives(), 4);
    }

    #[test]
    fn the_speed_table_holds_the_design_numbers() {
        let shots: Vec<i32> = Speed::ALL.iter().map(|speed| speed.shot_speed()).collect();
        assert_eq!(shots, [200, 260, 320]);
        assert!(shots[0] * 100 < shots[1] * 80, "Relaxed under 80% of Normal");
        let most: Vec<u32> = Speed::ALL.iter().map(|speed| speed.most_diving()).collect();
        assert_eq!(most, [3, 4, 5]);
        let gaps = |speed: Speed, stage: u32| {
            let mut game = game_at(stage, speed, 1);
            game.drones_at_start = 10;
            game.waiting.clear();
            game.world.drones = vec![
                Drone {
                    kind: Kind::Dart,
                    place: Place::at(0, 0),
                    hits_left: 1,
                    slot: None,
                    mode: Mode::Formation,
                };
                10
            ];
            game.dive_gap()
        };
        let seconds = |steps: u32| f64::from(steps) / 240.0;
        for (speed, first, last) in
            [(Speed::Relaxed, 3.4, 1.8), (Speed::Normal, 2.4, 1.2), (Speed::Fast, 1.8, 0.9)]
        {
            assert!((seconds(gaps(speed, 1)) - first).abs() < 0.02, "{speed:?}");
            assert!((seconds(gaps(speed, 20)) - last).abs() < 0.02, "{speed:?}");
            assert!(gaps(speed, 10) < gaps(speed, 9));
        }
        assert_eq!(game_at(1, Speed::Normal, 1).most_diving(), 1);
        assert_eq!(game_at(20, Speed::Normal, 1).most_diving(), 4);
        assert_eq!(game_at(20, Speed::Relaxed, 1).most_diving(), 3);
        assert_eq!(game_at(20, Speed::Fast, 1).most_diving(), 5);
        assert!((1..=20).all(|stage| game_at(stage, Speed::Fast, 1).most_diving() <= 5));
    }

    #[test]
    fn dives_come_more_often_as_fewer_drones_remain() {
        let mut game = game_at(8, Speed::Normal, 1);
        let full = game.dive_gap();
        game.world.drones = vec![
            Drone {
                kind: Kind::Dart,
                place: Place::at(0, 0),
                hits_left: 1,
                slot: None,
                mode: Mode::Formation,
            };
            2
        ];
        game.waiting.clear();
        let few = game.dive_gap();
        assert!(few * 100 < full * 70, "{few} against {full}");
    }

    #[test]
    fn drones_dive_one_at_a_time_at_first_and_come_home_to_their_places() {
        let mut game = game_at(1, Speed::Normal, 3);
        run(&mut game, CARD_STEPS, QUIET);
        let mut most = 0;
        let mut dived = std::collections::HashSet::new();
        let mut home_again = false;
        for _ in 0..12_000 {
            game.step(&QUIET);
            game.lives = 3;
            game.world.shots.clear();
            let count = game.world.drones.iter().filter(|drone| drone.is_diving()).count();
            most = most.max(count);
            for (index, drone) in game.world.drones.iter().enumerate() {
                if drone.is_diving() {
                    dived.insert(index);
                }
                home_again |= !dived.is_empty() && matches!(drone.mode, Mode::Returning(_));
            }
        }
        assert_eq!(most, 1, "stage 1 sends one at a time");
        assert!(home_again);
        assert!(
            game.world.drones.iter().filter(|drone| matches!(drone.mode, Mode::Formation)).count()
                >= 8
        );
    }

    #[test]
    fn a_dive_leaves_a_slot_empty_and_the_drone_comes_in_from_the_top_to_the_same_slot() {
        let mut game = playing(1);
        let slot = (2, 3);
        let at = slot_position(slot.0, slot.1);
        add(&mut game, Kind::Dart, at.0, at.1, diving(Kind::Dart, at.0, at.1), Some(slot));
        let last = game.world.drones.len() - 1;
        let mut was_returning = false;
        for _ in 0..6_000 {
            game.step(&QUIET);
            game.world.shots.clear();
            let drone = &game.world.drones[last];
            if matches!(drone.mode, Mode::Returning(_)) {
                if !was_returning {
                    assert!(drone.place.y < 0, "it comes in from above");
                }
                was_returning = true;
            }
            if was_returning && matches!(drone.mode, Mode::Formation) {
                break;
            }
        }
        let drone = &game.world.drones[last];
        assert!(matches!(drone.mode, Mode::Formation));
        assert_eq!((drone.place.x, drone.place.y), (at.0 * UNIT + game.sway(), at.1 * UNIT));
    }

    #[test]
    fn enemy_shots_lean_no_more_than_25_degrees_from_straight_down() {
        let mut game = game_at(18, Speed::Fast, 5);
        run(&mut game, CARD_STEPS, QUIET);
        let mut seen = 0;
        for step in 0..30_000_u32 {
            let right = (step / 400) % 2 == 0;
            game.step(&Input { right, left: !right, ..QUIET });
            game.lives = 3;
            for shot in &game.world.shots {
                seen += 1;
                assert!(shot.vy > 0);
                let ratio = i64::from(shot.vx.abs()) * 1000 / i64::from(shot.vy);
                assert!(ratio <= 480, "a shot leaning {ratio} thousandths");
            }
        }
        assert!(seen > 100);
    }

    #[test]
    fn holding_fire_keeps_two_volleys_in_the_air_one_every_point_one_five_seconds() {
        let mut game = playing(1);
        let fire = Input { fire: true, ..QUIET };
        let mut fired_at = Vec::new();
        let mut most = 0;
        for step in 0..600_u32 {
            if game.step(&fire).contains(&Event::Fired) {
                fired_at.push(step);
            }
            let mut volleys: Vec<u32> = game.world.bolts.iter().map(|bolt| bolt.volley).collect();
            volleys.dedup();
            most = most.max(volleys.len());
        }
        assert_eq!(most, 2);
        assert!(fired_at.len() >= 2);
        assert_eq!(fired_at[1] - fired_at[0], 36, "0.15 seconds");
        assert_eq!(game.fired as usize, fired_at.len());
        let nothing = run(&mut playing(1), 100, QUIET);
        assert!(
            !nothing.contains(&Event::Fired),
            "nobody has to hammer a key but nothing fires unheld"
        );
    }

    #[test]
    fn rapid_allows_four_volleys_and_a_shot_every_point_zero_nine_seconds() {
        let mut game = playing(1);
        game.rapid = RAPID_STEPS;
        let fire = Input { fire: true, ..QUIET };
        let mut fired_at = Vec::new();
        let mut most = 0;
        for step in 0..300_u32 {
            if game.step(&fire).contains(&Event::Fired) {
                fired_at.push(step);
            }
            let mut volleys: Vec<u32> = game.world.bolts.iter().map(|bolt| bolt.volley).collect();
            volleys.dedup();
            most = most.max(volleys.len());
        }
        assert_eq!(most, 4);
        assert_eq!(fired_at[1] - fired_at[0], RAPID_FIRE_STEPS);
        const { assert!(RAPID_FIRE_STEPS * 100 >= 9 * 240 && RAPID_FIRE_STEPS * 100 < 9 * 240 + 100) };
    }

    #[test]
    fn twin_fires_two_bolts_side_by_side_and_fan_three_in_a_fan() {
        let fire = Input { fire: true, ..QUIET };
        let mut game = playing(1);
        game.twin = TWIN_STEPS;
        game.step(&fire);
        assert_eq!(game.world.bolts.len(), 2);
        assert_eq!(game.world.bolts[1].place.x - game.world.bolts[0].place.x, 10 * UNIT);
        assert_eq!(game.fired, 2);
        let mut game = playing(1);
        game.fan = FAN_STEPS;
        game.step(&fire);
        let bolts = &game.world.bolts;
        assert_eq!(bolts.len(), 3);
        assert_eq!(bolts[0].vx, -bolts[2].vx);
        assert_eq!(bolts[1].vx, 0);
        assert!(bolts[2].vx > 0);
        assert_eq!(game.fired, 3);
    }

    #[test]
    fn a_bolt_that_hits_counts_toward_the_accuracy_and_one_that_misses_does_not() {
        let mut game = playing(1);
        let fire = Input { fire: true, ..QUIET };
        game.step(&fire);
        assert_eq!(game.accuracy(), 0);
        add(&mut game, Kind::Dart, 200, 120, Mode::Formation, Some((1, 4)));
        game.fired += 1;
        shoot(&mut game);
        assert_eq!(game.accuracy(), 500, "two shots fired and one hit");
    }

    #[test]
    fn a_capsule_gives_each_effect_and_its_time() {
        let cases = [
            (Power::Twin, TWIN_STEPS, 20),
            (Power::Fan, FAN_STEPS, 15),
            (Power::Rapid, RAPID_STEPS, 20),
        ];
        for (power, steps, seconds) in cases {
            assert_eq!(steps, seconds * 240);
            let mut game = playing(1);
            let ship = game.world.ship;
            game.world.capsules.push(Capsule { power, place: Place::at(ship.x, ship.y()) });
            let events = game.step(&QUIET);
            assert!(events.contains(&Event::Caught(power)));
            assert_eq!(game.score(), 50);
            assert_eq!(game.timer(power), Some(Timer { left: steps, total: steps }));
            run(&mut game, 240, QUIET);
            assert_eq!(game.timer(power).map(|timer| timer.left), Some(steps - 240));
            run(&mut game, steps, QUIET);
            assert_eq!(game.timer(power), None);
        }
    }

    #[test]
    fn twin_and_fan_replace_each_other_and_rapid_works_with_either() {
        let mut game = playing(1);
        let mut events = Vec::new();
        game.take_effect(Power::Twin);
        game.take_effect(Power::Rapid);
        assert!(game.timer(Power::Twin).is_some() && game.timer(Power::Rapid).is_some());
        game.take_effect(Power::Fan);
        assert!(game.timer(Power::Twin).is_none(), "the last one caught wins");
        assert!(game.timer(Power::Fan).is_some() && game.timer(Power::Rapid).is_some());
        game.take_effect(Power::Twin);
        assert!(game.timer(Power::Fan).is_none() && game.timer(Power::Twin).is_some());
        game.award(0, &mut events);
        game.twin = 100;
        game.take_effect(Power::Twin);
        assert_eq!(game.timer(Power::Twin).unwrap().left, TWIN_STEPS, "a second catch starts over");
    }

    #[test]
    fn a_shield_takes_the_next_hit_and_lasts_until_it_does_or_the_stage_ends() {
        let mut game = playing(1);
        game.take_effect(Power::Shield);
        assert!(game.has_shield());
        run(&mut game, 5_000, QUIET);
        assert!(game.has_shield(), "no time limit");
        let ship = game.world.ship;
        game.world.shots.push(Shot::at_angle(ship.x, ship.y(), 0, 260));
        let events = game.step(&QUIET);
        assert!(events.contains(&Event::ShieldBroke));
        assert_eq!((game.lives(), game.has_shield()), (3, false));
        assert!(!game.is_ship_out());
        game.world.shots.push(Shot::at_angle(ship.x, ship.y(), 0, 260));
        assert!(game.step(&QUIET).contains(&Event::LifeLost { lives: 2 }));

        let mut game = playing(1);
        game.take_effect(Power::Shield);
        game.world.drones.clear();
        add(&mut game, Kind::Dart, 200, 120, Mode::Formation, Some((1, 4)));
        shoot(&mut game);
        assert_eq!(game.phase(), Phase::Cleared);
        assert!(!game.has_shield());
    }

    #[test]
    fn a_shield_takes_a_diving_drones_touch_as_well() {
        let mut game = playing(1);
        game.take_effect(Power::Shield);
        let ship = game.world.ship;
        add(&mut game, Kind::Dart, 210, 300, Mode::Formation, None);
        let last = game.world.drones.len() - 1;
        game.world.drones[last].place = Place::at(ship.x, ship.y());
        let events = game.step(&QUIET);
        assert!(events.contains(&Event::ShieldBroke));
        assert_eq!(game.lives(), 3);
        assert_eq!(game.world.drones.len(), 1, "the drone is gone with the shield");
    }

    #[test]
    fn a_life_capsule_gives_a_life_up_to_five_and_a_lost_life_ends_every_effect() {
        let mut game = playing(1);
        game.take_effect(Power::Life);
        assert_eq!(game.lives(), 4);
        game.take_effect(Power::Life);
        game.take_effect(Power::Life);
        assert_eq!(game.lives(), 5);
        game.take_effect(Power::Fan);
        game.take_effect(Power::Rapid);
        let ship = game.world.ship;
        game.world.shots.push(Shot::at_angle(ship.x, ship.y(), 0, 260));
        game.step(&QUIET);
        for power in [Power::Twin, Power::Fan, Power::Rapid] {
            assert_eq!(game.timer(power), None);
        }
        assert_eq!(game.lives(), 4);
    }

    #[test]
    fn capsules_drop_one_time_in_eight_from_a_diver_and_one_in_three_from_a_prism() {
        let dropped = |kind: Kind, diving_now: bool, tries: u32| {
            let mut game = playing(6);
            let mut drops = 0;
            for _ in 0..tries {
                game.world.capsules.clear();
                let mode = if diving_now { diving(kind, 200, 120) } else { Mode::Formation };
                add(&mut game, kind, 200, 120, mode, None);
                if kind == Kind::Prism {
                    shoot(&mut game);
                }
                shoot(&mut game);
                drops += u32::from(!game.world.capsules.is_empty());
            }
            drops
        };
        let darts = dropped(Kind::Dart, true, 2_400);
        assert!((250..=350).contains(&darts), "{darts} of 2400 in 8");
        assert_eq!(dropped(Kind::Dart, false, 300), 0, "a drone in formation leaves none");
        let prisms = dropped(Kind::Prism, false, 1_200);
        assert!((350..=450).contains(&prisms), "{prisms} of 1200 in 3");
        let diving_prisms = dropped(Kind::Prism, true, 1_200);
        assert!((350..=450).contains(&diving_prisms));
    }

    #[test]
    fn the_kind_of_capsule_follows_the_weights_and_no_life_drops_at_five_lives() {
        let mut game = playing(1);
        let mut counts = std::collections::HashMap::new();
        for _ in 0..10_000 {
            game.world.capsules.clear();
            game.drop_capsule(100 * UNIT, 100 * UNIT);
            *counts.entry(game.world.capsules[0].power).or_insert(0_u32) += 1;
        }
        for (power, weight) in Power::WEIGHTS {
            let seen = counts[&power];
            assert!(seen.abs_diff(weight * 100) < 250, "{power:?}: {seen} for {weight}%");
        }
        game.lives = MOST_LIVES;
        for _ in 0..5_000 {
            game.world.capsules.clear();
            game.drop_capsule(100 * UNIT, 100 * UNIT);
            assert_ne!(game.world.capsules[0].power, Power::Life);
        }
    }

    #[test]
    fn at_most_two_capsules_fall_and_they_fall_at_120_units_a_second() {
        let mut game = playing(1);
        for _ in 0..10 {
            game.drop_capsule(100 * UNIT, 100 * UNIT);
        }
        assert_eq!(game.world.capsules.len(), 2);
        let y = game.world.capsules[0].place.y;
        run(&mut game, 240, QUIET);
        assert_eq!(game.world.capsules[0].place.y - y, 120 * UNIT);
        assert_eq!(per_step(CAPSULE_SPEED) * 240, 120 * UNIT);
        run(&mut game, 2_000, QUIET);
        assert!(game.world.capsules.is_empty(), "a missed capsule is gone");
    }

    #[test]
    fn the_same_seed_gives_the_same_drops() {
        let drops = |seed| {
            let mut game = Game::new(Speed::Normal, 6, Random::seeded(seed));
            run(&mut game, CARD_STEPS, QUIET);
            let mut kinds = Vec::new();
            for _ in 0..40 {
                game.world.capsules.clear();
                game.drop_capsule(0, 0);
                kinds.push(game.world.capsules[0].power);
            }
            kinds
        };
        assert_eq!(drops(7), drops(7));
        assert_ne!(drops(7), drops(8));
    }

    #[test]
    fn the_keys_bring_the_ship_to_360_units_a_second_in_an_eighth_of_a_second() {
        let mut game = playing(1);
        let start = game.world.ship.x;
        let right = Input { right: true, ..QUIET };
        let mut last = 0;
        for step in 1..=60 {
            game.step(&right);
            let moved = game.world.ship.x - game.world.ship.before_x;
            if step == 30 {
                assert_eq!(moved, per_step(KEY_SPEED), "top speed after an eighth of a second");
            }
            assert!(moved >= last, "it only speeds up");
            last = moved;
        }
        assert!(game.world.ship.x > start);
        game.step(&QUIET);
        assert_eq!(
            game.world.ship.x, game.world.ship.before_x,
            "it stops the moment the key comes up"
        );
        let at = game.world.ship.x;
        game.step(&right);
        assert!(game.world.ship.x - at < per_step(KEY_SPEED) / 20, "a tap makes a small move");
    }

    #[test]
    fn shift_drops_the_keyboard_ship_to_forty_percent_and_both_keys_cancel() {
        let top = |input: Input| {
            let mut game = playing(1);
            for _ in 0..60 {
                game.step(&input);
            }
            game.world.ship.x - game.world.ship.before_x
        };
        let fast = top(Input { right: true, ..QUIET });
        let slow = top(Input { right: true, slow: true, ..QUIET });
        assert_eq!(slow, fast * 40 / 100);
        assert_eq!(top(Input { right: true, left: true, ..QUIET }), 0);
        assert_eq!(top(Input { left: true, ..QUIET }), -fast);
    }

    #[test]
    fn the_mouse_moves_the_ship_but_never_more_than_five_units_in_a_step() {
        let mut game = playing(1);
        let start = game.world.ship.x;
        game.step(&Input { motion: 100 * UNIT, ..QUIET });
        assert_eq!(game.world.ship.x - start, 5 * UNIT);
        let mut steps = 1;
        while game.world.ship.x < start + 100 * UNIT {
            game.step(&QUIET);
            steps += 1;
            assert!(game.world.ship.x - game.world.ship.before_x <= MOST_STEP);
        }
        assert_eq!(steps, 20);
        game.step(&Input { motion: -3 * UNIT, ..QUIET });
        assert_eq!(game.world.ship.x, start + 97 * UNIT);
        game.step(&Input { motion: 10_000 * UNIT, ..QUIET });
        for _ in 0..200 {
            game.step(&QUIET);
        }
        assert_eq!(game.world.ship.x, 406 * UNIT, "the ship stays in the field");
    }

    #[test]
    fn a_boss_stage_keeps_the_damage_after_a_lost_life_and_pays_its_points() {
        let mut game = playing(5);
        let boss = game.boss.as_mut().unwrap();
        boss.step(game.world.ship.x, game.world.ship.y(), &mut Random::seeded(1));
        let pod = boss.parts()[0].place;
        game.world.bolts.push(Bolt::fired(pod.x, pod.y, 0, 9));
        let events = game.step(&QUIET);
        assert!(events.contains(&Event::Hit));
        let left = game.boss().unwrap().left();
        assert_eq!(left, game.boss().unwrap().total() - 1);
        let ship = game.world.ship;
        game.world.shots.push(Shot::at_angle(ship.x, ship.y(), 0, 260));
        game.step(&QUIET);
        assert_eq!(game.lives(), 2);
        assert_eq!(game.boss().unwrap().left(), left, "the damage stays");
    }

    #[test]
    fn each_boss_part_scores_five_hundred_and_leaves_a_capsule_and_the_boss_pays_its_points() {
        for (stage, points, flawless) in
            [(5, 3_000, true), (10, 5_000, false), (15, 7_000, true), (20, 10_000, true)]
        {
            let mut game = playing(stage);
            game.life_lost_in_stage = !flawless;
            let count = game.boss().unwrap().parts().len();
            let mut events = Vec::new();
            let mut capsules = 0;
            for index in 0..count - 1 {
                game.world.capsules.clear();
                let boss = game.boss.as_mut().unwrap();
                for part in boss.parts_mut_for_test() {
                    part.stance = Stance::Open;
                }
                let place = boss.parts()[index].place;
                boss.parts_mut_for_test()[index].left = 1;
                game.world.bolts.push(Bolt::fired(place.x, place.y, 0, 9));
                events.extend(game.hit_for_test());
                capsules += game.world.capsules.len();
            }
            let boss = game.boss.as_mut().unwrap();
            let last = boss.parts()[count - 1].place;
            for part in boss.parts_mut_for_test() {
                part.stance = Stance::Open;
            }
            boss.parts_mut_for_test()[count - 1].left = 1;
            game.world.bolts.push(Bolt::fired(last.x, last.y, 0, 9));
            events.extend(game.hit_for_test());
            let lost =
                events.iter().filter(|event| matches!(event, Event::PartLost { .. })).count();
            assert_eq!(lost, count, "stage {stage}");
            assert_eq!(
                capsules,
                count - 1,
                "one capsule for each part but the last, which ends the stage"
            );
            let wanted = points + if flawless { 2_000 } else { 0 };
            assert!(
                events.contains(&Event::BossBeaten { points: wanted }),
                "stage {stage}: {events:?}"
            );
            let stage_bonus = game.accuracy() + if flawless { FLAWLESS_BONUS } else { 0 };
            assert_eq!(game.score(), count as u32 * 500 + wanted + stage_bonus);
            assert_eq!(game.phase(), Phase::Cleared);
        }
    }

    #[test]
    fn the_rounds_after_stage_20_come_a_step_harder_for_two_rounds_and_then_stay() {
        let steps: Vec<u32> = [1, 20, 21, 40, 41, 60, 61, 100]
            .iter()
            .map(|&s| game_at(s, Speed::Normal, 1).round_step())
            .collect();
        assert_eq!(steps, [0, 0, 1, 1, 2, 2, 2, 2]);
        assert_eq!(game_at(21, Speed::Normal, 1).stage_name(), "First Light");
        assert_eq!(game_at(35, Speed::Normal, 1).boss().map(Boss::kind), Some(BossKind::Orrery));
        assert_eq!(game_at(5, Speed::Normal, 1).boss().unwrap().total(), 54);
        assert_eq!(game_at(25, Speed::Normal, 1).boss().unwrap().total(), 68);
        assert_eq!(game_at(35, Speed::Normal, 1).boss().unwrap().total(), 96);
        assert_eq!(game_at(55, Speed::Normal, 1).boss().unwrap().total(), 113);
        assert_eq!(game_at(75, Speed::Normal, 1).boss().unwrap().total(), 113);
        let shot = |stage| game_at(stage, Speed::Normal, 1).enemy_shot_speed();
        assert!(shot(1) < shot(21) && shot(21) < shot(41) && shot(41) == shot(81));
        let gap = |stage| {
            let mut game = game_at(stage, Speed::Normal, 1);
            game.drones_at_start = game.waiting.len() as u32;
            game.dive_gap()
        };
        assert!(gap(59) < gap(39) && gap(39) < gap(19));
    }

    #[test]
    fn two_games_with_one_seed_and_one_list_of_inputs_end_in_the_same_step_with_the_same_score() {
        let play = |seed| {
            let mut game = Game::new(Speed::Fast, 11, Random::seeded(seed));
            let mut step = 0_u32;
            while game.phase() != Phase::Over && step < 60_000 {
                let wave = (step / 90) % 4;
                let input =
                    Input { left: wave == 0, right: wave == 2, fire: step % 7 < 5, ..QUIET };
                game.step(&input);
                if game.phase() == Phase::Cleared {
                    game.next_stage();
                }
                step += 1;
            }
            (step, game.score(), game.stage(), game.lives())
        };
        assert_eq!(play(5), play(5));
        let (steps, score, _, _) = play(5);
        assert!(steps > 1_000, "the game lasts: {steps} steps, {score} points");
        assert_ne!(play(5), play(6));
    }

    /// Every speed of every thing in the game, at the top step, against
    /// the limit.
    #[test]
    fn nothing_moves_more_than_five_units_in_a_step_at_any_speed_in_any_round() {
        for step in 0..=2_i32 {
            let percent = 100 + ROUND_PERCENT * step;
            let dives = [
                DART_SPEED,
                KITE_SPEED,
                SEED_SPEED,
                PRISM_SPEED,
                flight::ENTRY_SPEED,
                flight::HOME_SPEED,
            ];
            for speed in dives {
                assert!(per_step(speed) * percent / 100 <= MOST_STEP, "{speed}");
            }
            for speed in Speed::ALL {
                assert!(per_step(speed.shot_speed() * percent / 100) <= MOST_STEP);
            }
        }
        assert!(per_step(BOLT_SPEED) <= MOST_STEP);
        assert!(per_step(KEY_SPEED) <= MOST_STEP);
    }

    #[test]
    fn a_bolt_and_a_diving_drone_never_pass_through_each_other_at_any_speed() {
        for kind in Kind::ALL {
            let drone_speeds =
                [DART_SPEED, KITE_SPEED, SEED_SPEED, PRISM_SPEED, flight::ENTRY_SPEED];
            for speed in drone_speeds {
                for round in 0..=2 {
                    let down = per_step(speed) * (100 + ROUND_PERCENT * round) / 100;
                    for phase in (0..256).step_by(5) {
                        let (mut drone_y, mut bolt_y) = (300 * UNIT + phase, 420 * UNIT);
                        let mut met = false;
                        while bolt_y > drone_y - 40 * UNIT {
                            drone_y += down;
                            bolt_y -= per_step(BOLT_SPEED);
                            met |= overlap(0, bolt_y, BOLT, 0, drone_y, kind.half());
                        }
                        assert!(met, "{kind:?} at {speed}, round {round}, phase {phase}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_enemy_shot_never_passes_through_the_core_at_any_speed() {
        for speed in Speed::ALL {
            for round in 0..=2 {
                let down = per_step(speed.shot_speed() * (100 + ROUND_PERCENT * round) / 100);
                for phase in (0..256).step_by(3) {
                    let ship = crate::world::Ship::default();
                    let mut shot = Shot::at_angle(ship.x, 300 * UNIT + phase, 0, 100);
                    let mut met = false;
                    while shot.place.y < ship.y() + 30 * UNIT {
                        shot.place.move_by(0, down);
                        met |= ship.is_hit_by_shot(&shot);
                    }
                    assert!(met, "{speed:?} round {round} phase {phase}");
                }
            }
        }
    }

    #[test]
    fn the_ship_cannot_be_hit_while_it_is_out_and_a_capsule_cannot_be_caught() {
        let mut game = playing(1);
        game.ship_out = 100;
        let ship = game.world.ship;
        game.world.shots.push(Shot::at_angle(ship.x, ship.y(), 0, 260));
        game.world
            .capsules
            .push(Capsule { power: Power::Twin, place: Place::at(ship.x, ship.y()) });
        let events = game.step(&QUIET);
        assert!(events.is_empty());
        assert_eq!(game.lives(), 3);
        assert!(overlap(ship.x, ship.y(), SHIP_SHAPE, ship.x, ship.y(), SHIP_SHAPE));
    }

    /// The robot's choice of where the ship should be: under the lowest
    /// drone, or under the lowest boss part that takes bolts, a little
    /// ahead of one that moves.
    fn robot(game: &Game) -> Input {
        let world = game.world();
        let ship = world.ship;
        let mut target: Option<(i32, i32)> = None;
        if let Some(boss) = game.boss() {
            for part in boss.parts().iter().filter(|part| part.stance == Stance::Open) {
                let lead = (part.place.x - part.place.before_x) * 130;
                if target.is_none_or(|(_, y)| part.place.y > y) {
                    target = Some((part.place.x + lead, part.place.y));
                }
            }
        }
        if target.is_none() {
            for drone in &world.drones {
                let (x, y) = (drone.place.x, drone.place.y);
                let inside = y > 0 && y < ship.y() - 40 * UNIT && x > 0 && x < 420 * UNIT;
                if inside && target.is_none_or(|(_, best)| y > best) {
                    target = Some((x, y));
                }
            }
        }
        let wanted = target.map_or(ship.x, |(x, _)| x);
        Input {
            left: wanted < ship.x - 2 * UNIT,
            right: wanted > ship.x + 2 * UNIT,
            fire: true,
            ..QUIET
        }
    }

    /// Checks every moving thing against the limit of 5 units a step.
    fn check_speeds(game: &Game) {
        let world = game.world();
        for bolt in &world.bolts {
            assert!(bolt.place.last_move() <= MOST_STEP);
        }
        for shot in &world.shots {
            assert!(shot.place.last_move() <= MOST_STEP);
        }
        for drone in &world.drones {
            assert!(drone.place.last_move() <= MOST_STEP, "{:?} {:?}", drone.kind, drone.place);
        }
        for capsule in &world.capsules {
            assert!(capsule.place.last_move() <= MOST_STEP);
        }
        assert!((world.ship.x - world.ship.before_x).abs() <= MOST_STEP);
        if let Some(boss) = game.boss() {
            for part in boss.parts() {
                assert!(part.place.last_move() <= MOST_STEP);
            }
        }
    }

    /// Plays stages `first` to `last` with the robot and lives that never
    /// run out, and returns how many steps each took.
    fn robot_plays(first: u32, last: u32, speed: Speed) -> Vec<u32> {
        let mut game = Game::new(speed, first, Random::seeded(2026));
        let mut times = Vec::new();
        let limit = 5 * 60 * STEPS_PER_SECOND;
        for stage in first..=last {
            assert_eq!(game.stage(), stage);
            let mut steps = 0;
            while game.phase() != Phase::Cleared {
                let input = robot(&game);
                game.lives = MOST_LIVES;
                game.step(&input);
                check_speeds(&game);
                steps += 1;
                assert!(
                    steps <= limit,
                    "stage {stage} ({}) is not done in five minutes",
                    game.stage_name()
                );
            }
            times.push(steps);
            game.next_stage();
        }
        times
    }

    #[test]
    fn a_robot_finishes_every_stage_and_every_boss_of_round_one_in_five_minutes() {
        let times = robot_plays(1, 20, Speed::Normal);
        assert_eq!(times.len(), 20);
        let slowest = times.iter().max().copied().unwrap_or(0);
        assert!(slowest < 5 * 60 * STEPS_PER_SECOND, "{times:?}");
    }

    #[test]
    fn a_robot_finishes_every_stage_and_every_boss_at_the_top_step_in_five_minutes() {
        let times = robot_plays(41, 60, Speed::Fast);
        assert_eq!(times.len(), 20);
    }
}
