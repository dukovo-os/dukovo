// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The four bosses of Zenith Zappers: the Lantern, the Loom, the Orrery
//! and the Zenith.
//!
//! A [`Boss`] is a set of [`Part`]s, each with a strength, a place and a
//! box in which a bolt hits it, and a set of attackers, each tied to one
//! part. An attacker counts its steps down to a volley; for the last
//! [`WARNING_STEPS`] of them its part's [`Part::warning`] runs from 1 up to
//! [`WARNING_STEPS`], so the part brightens steadily for half a second
//! before anything leaves it, and a thread's gap is shown in
//! [`Boss::marks`] for the same time. Nothing flashes: the warning only
//! grows. [`Boss::step`] returns what the boss launched, and the game turns
//! each [`Spawn`] into shots and drones.
//!
//! A boss is moved in whole numbers like everything else: its parts glide
//! or orbit by sines of sixteenths of a degree, and a round after the
//! twentieth stage makes the parts a quarter stronger and the attacks and
//! the motion a quarter quicker for each step (`percent` below is 100,
//! 125 or 150). When a fight feels unfair, read [`Boss::step`] and the
//! `fire` function for the attack in question, then the tests at the
//! bottom, which pin every warning and every thread's gap.

use std::num::NonZeroU32;

use game_kit::random::Random;

use crate::world::{
    BOLT, Bolt, FIELD_WIDTH, Half, Place, STEPS_PER_SECOND, Shot, UNIT, cosine16, overlap,
    per_step, sine16,
};

/// How long before an attack its part starts to brighten, in steps: half
/// a second.
pub const WARNING_STEPS: u32 = 120;
/// The points for each part shot away.
pub const POINTS_PER_PART: u32 = 500;
/// The extra points for a boss beaten with no life lost in the fight.
pub const FLAWLESS_POINTS: u32 = 2_000;
/// How fast an aimed pair flies, in units a second.
pub const PAIR_SPEED: i32 = 230;
/// How fast the shots of a ring fly, in units a second.
pub const RING_SPEED: i32 = 105;
/// How fast a thread's shots fall, in units a second.
pub const THREAD_SPEED: i32 = 100;
/// How fast an aimed three flies, in units a second.
pub const THREES_SPEED: i32 = 240;
/// The units between the shots of a thread. The ship is hit on its core
/// alone and a shot by its middle alone, so shots closer together than
/// the two of them are wide leave the ship no way through but the gap.
pub const THREAD_SPACING: i32 = 12;
/// The units either side of a thread's gap in which no shot is placed.
pub const GAP_HALF: i32 = 44;
/// The units either side of a gap's middle that the mark shows.
pub const MARK_HALF: i32 = 26;
/// The turn between one ring and the next, in degrees.
const RING_TURN: i32 = 17;
/// The least steps between the end of one attack and the warning of the
/// next.
const MIN_IDLE: u32 = 60;
/// How long the Zenith waits between its parts, in steps: the warning,
/// the wave of Darts and the time they need to come in.
const INTERLUDE_STEPS: u32 = 420;
/// How many steps after a part is lost the Zenith's wave of Darts flies
/// in: [`WARNING_STEPS`] of warning and 60 more.
const WAVE_AFTER: u32 = WARNING_STEPS + 60;
/// The units a boss's turning is counted in: this many to a sixteenth of
/// a degree, so that a rate of 3 sixteenths a step can be scaled by a
/// round's percentage without losing the fraction.
const SPIN_SCALE: i64 = 10_000;
/// How many places a thread's gap may be centered on, 12 units apart
/// from 60 across.
const GAP_PLACES: NonZeroU32 = NonZeroU32::new(26).unwrap();

/// The four bosses.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Kind {
    /// Stage 5: a lamp with a pod on each side.
    Lantern,
    /// Stage 10: a frame with a shuttle that lays threads.
    Loom,
    /// Stage 15: a core ringed by three moons.
    Orrery,
    /// Stage 20: three parts in turn.
    Zenith,
}

impl Kind {
    /// The bosses, in the order of their stages.
    pub const ALL: [Kind; 4] = [Kind::Lantern, Kind::Loom, Kind::Orrery, Kind::Zenith];

    /// The name a stage file gives the boss, in lower case.
    pub fn from_word(word: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.word() == word)
    }

    /// The boss's name in a stage file.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Lantern => "lantern",
            Kind::Loom => "loom",
            Kind::Orrery => "orrery",
            Kind::Zenith => "zenith",
        }
    }

    /// The name the strip and the reader use.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Lantern => "The Lantern",
            Kind::Loom => "The Loom",
            Kind::Orrery => "The Orrery",
            Kind::Zenith => "The Zenith",
        }
    }

    /// The stage, in a round, that the boss ends.
    pub fn stage(self) -> u32 {
        match self {
            Kind::Lantern => 5,
            Kind::Loom => 10,
            Kind::Orrery => 15,
            Kind::Zenith => 20,
        }
    }

    /// The points for the boss itself, when its last part is gone.
    pub fn points(self) -> u32 {
        match self {
            Kind::Lantern => 3_000,
            Kind::Loom => 5_000,
            Kind::Orrery => 7_000,
            Kind::Zenith => 10_000,
        }
    }
}

/// How a part answers a bolt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stance {
    /// Bolts pass through, as the part is not in the fight.
    Inert,
    /// Bolts stop on it and do no harm.
    Shielded,
    /// Bolts stop on it and take away a point of its strength.
    Open,
}

/// A part of a boss.
#[derive(Clone, Debug)]
pub struct Part {
    /// What the reader calls it.
    pub name: &'static str,
    /// Its strength when whole.
    pub strength: u32,
    /// Its strength left; it is shot away at 0.
    pub left: u32,
    /// Where its middle is.
    pub place: Place,
    /// Half the size of the box in which a bolt meets it.
    pub half: Half,
    /// How far into its warning it is, from 0 (none) to
    /// [`WARNING_STEPS`]; the drawing brightens it in proportion.
    pub warning: u32,
    /// How it answers a bolt now.
    pub stance: Stance,
}

impl Part {
    fn new(name: &'static str, strength: u32, half: Half) -> Part {
        Part {
            name,
            strength,
            left: strength,
            place: Place::default(),
            half,
            warning: 0,
            stance: Stance::Inert,
        }
    }

    /// Whether the part is still whole enough to fight.
    pub fn is_alive(&self) -> bool {
        self.left > 0
    }
}

/// A thread's gap, marked before its row falls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mark {
    /// The left end of the marked column, in units.
    pub from: i32,
    /// The right end of the marked column, in units.
    pub to: i32,
    /// How far into the warning the row is, from 1 to [`WARNING_STEPS`].
    pub warning: u32,
}

/// What a boss launched in a step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Spawn {
    /// A shot.
    Shot(Shot),
    /// A Dart that dives from (`x`, `y`), swinging out to `side`.
    Dart {
        /// Where it starts across, in 256ths of a unit.
        x: i32,
        /// Where it starts down, in 256ths of a unit.
        y: i32,
        /// The side it swings out to, -1 or 1.
        side: i32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Attack {
    /// Two parallel shots aimed at the ship.
    Pair,
    /// Eight shots in a circle, turned a little from the last ring.
    Ring,
    /// A row of shots with one gap.
    Thread,
    /// A pair of Darts that dive at once.
    Darts,
    /// Three aimed shots from each gap of the Orrery's ring, or from the
    /// Zenith's core.
    Threes,
}

#[derive(Clone, Debug)]
struct Attacker {
    part: usize,
    attack: Attack,
    /// What its coming volley is: the same as `attack` unless the attacker
    /// alternates, which is chosen when its warning starts.
    next: Attack,
    /// How many volleys it has fired.
    fired: u32,
    /// Steps from the moment the attacker goes live to its first volley.
    first: u32,
    /// Steps from one volley to the next.
    every: u32,
    countdown: u32,
    was_live: bool,
    gap: Option<i32>,
}

/// A boss.
#[derive(Clone, Debug)]
pub struct Boss {
    kind: Kind,
    parts: Vec<Part>,
    plates: Vec<Place>,
    attackers: Vec<Attacker>,
    percent: u32,
    drift: i64,
    spin: i64,
    ring_turn: i32,
    direction: i32,
    phase: usize,
    interlude: u32,
    wave: Option<(usize, u32)>,
}

/// What a bolt that reached a boss did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strike {
    /// The bolt stopped on a part that takes no harm, or on a plate.
    Absorbed,
    /// The bolt took a point of strength from a part.
    Part {
        /// Which part, as an index into [`Boss::parts`].
        index: usize,
        /// Whether the part is now shot away.
        lost: bool,
    },
}

/// The steps in `tenths` of a second.
fn steps(tenths: u32) -> u32 {
    tenths * STEPS_PER_SECOND / 10
}

/// The point at `sixteenths` of a degree on a circle of `radius` units
/// around (`x`, `y`), in 256ths of a unit.
fn orbit(x: i32, y: i32, radius: i32, sixteenths: i32) -> (i32, i32) {
    let reach = i64::from(radius * UNIT);
    let across = (reach * sine16(sixteenths) / game_kit::angles::ONE) as i32;
    let down = -((reach * cosine16(sixteenths) / game_kit::angles::ONE) as i32);
    (x + across, y + down)
}

impl Boss {
    /// The boss `kind` at round step `step` (0 for the first round, 1 and
    /// 2 for the two harder ones that follow, and 2 from then on).
    pub fn new(kind: Kind, step: u32) -> Boss {
        let percent = 100 + 25 * step.min(2);
        let mut parts = Vec::new();
        let mut attackers = Vec::new();
        let mut part = |name, strength: u32, half| {
            parts.push(Part::new(name, (strength * percent).div_ceil(100), half));
            parts.len() - 1
        };
        let mut attacker = |part, attack, first: u32, every: u32| {
            let scale = |steps: u32| (steps * 100 / percent).max(WARNING_STEPS + MIN_IDLE);
            attackers.push(Attacker {
                part,
                attack,
                next: attack,
                fired: 0,
                first: scale(first),
                every: scale(every),
                countdown: 0,
                was_live: false,
                gap: None,
            });
        };
        match kind {
            Kind::Lantern => {
                let left = part("Left pod", 12, Half::of(26, 34));
                let right = part("Right pod", 12, Half::of(26, 34));
                let lamp = part("Lamp", 30, Half::of(76, 86));
                attacker(left, Attack::Pair, steps(20), steps(30));
                attacker(right, Attack::Pair, steps(35), steps(30));
                attacker(lamp, Attack::Ring, steps(20), steps(26));
            }
            Kind::Loom => {
                let shuttle = part("Shuttle", 40, Half::of(60, 22));
                attacker(shuttle, Attack::Thread, steps(20), steps(34));
            }
            Kind::Orrery => {
                for name in ["First moon", "Second moon", "Third moon"] {
                    part(name, 10, Half::of(22, 22));
                }
                let core = part("Core", 45, Half::of(40, 40));
                attacker(core, Attack::Threes, steps(20), steps(24));
            }
            Kind::Zenith => {
                let left = part("Left wing", 15, Half::of(60, 38));
                let right = part("Right wing", 15, Half::of(60, 38));
                let bar = part("Crossbar", 30, Half::of(124, 10));
                let core = part("Core", 40, Half::of(30, 96));
                attacker(left, Attack::Pair, steps(20), steps(30));
                attacker(right, Attack::Pair, steps(35), steps(30));
                attacker(bar, Attack::Thread, steps(20), steps(34));
                attacker(core, Attack::Ring, steps(20), steps(24));
            }
        }
        let mut boss = Boss {
            kind,
            parts,
            plates: Vec::new(),
            attackers,
            percent,
            drift: 0,
            spin: 0,
            ring_turn: 0,
            direction: 1,
            phase: 0,
            interlude: 0,
            wave: None,
        };
        boss.parts[0].place = Place::at(210 * UNIT, 79 * UNIT);
        boss.place_parts();
        for part in &mut boss.parts {
            part.place = Place::at(part.place.x, part.place.y);
        }
        boss.set_stances();
        boss
    }

    /// Which boss it is.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The parts, in the order they are shot away in.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The middles of the Zenith's circling plates' blocks, which stop
    /// bolts while its core is in the fight.
    pub fn plates(&self) -> &[Place] {
        &self.plates
    }

    /// The strength of all parts when whole.
    pub fn total(&self) -> u32 {
        self.parts.iter().map(|part| part.strength).sum()
    }

    /// The strength left in all parts.
    pub fn left(&self) -> u32 {
        self.parts.iter().map(|part| part.left).sum()
    }

    /// Where each part ends on the bar of strength, as a count of
    /// strength from the start; the last is [`Boss::total`].
    pub fn notches(&self) -> Vec<u32> {
        let mut sum = 0;
        self.parts
            .iter()
            .map(|part| {
                sum += part.strength;
                sum
            })
            .collect()
    }

    /// The parts, for tests that set up a fight.
    #[cfg(test)]
    pub(crate) fn parts_mut_for_test(&mut self) -> &mut [Part] {
        &mut self.parts
    }

    /// Whether every part is shot away.
    pub fn is_beaten(&self) -> bool {
        self.parts.iter().all(|part| !part.is_alive())
    }

    /// Whether the Lantern's shutters are open, which is when both its
    /// pods are gone.
    pub fn is_open(&self) -> bool {
        self.kind == Kind::Lantern && !self.parts[0].is_alive() && !self.parts[1].is_alive()
    }

    /// The Zenith's phase: 0 for the wings, 1 for the crossbar, 2 for the
    /// core.
    pub fn phase(&self) -> usize {
        self.phase
    }

    /// Whether the Zenith is between two parts.
    pub fn is_between_parts(&self) -> bool {
        self.interlude > 0
    }

    /// The circling angle of the moons or plates, in sixteenths of a
    /// degree, for drawing.
    pub fn spin(&self) -> i32 {
        self.orbit_angle()
    }

    /// The columns marked for the threads about to fall, each with how far
    /// into its warning it is.
    pub fn marks(&self) -> Vec<Mark> {
        self.attackers
            .iter()
            .filter(|attacker| attacker.was_live && attacker.countdown <= WARNING_STEPS)
            .filter_map(|attacker| {
                let gap = attacker.gap?;
                Some(Mark {
                    from: gap - MARK_HALF,
                    to: gap + MARK_HALF,
                    warning: WARNING_STEPS + 1 - attacker.countdown,
                })
            })
            .collect()
    }

    fn orbit_angle(&self) -> i32 {
        (self.spin / SPIN_SCALE) as i32
    }

    fn center(&self) -> (i32, i32) {
        match self.kind {
            Kind::Lantern => {
                let swing = orbit(0, 0, 100, (self.drift / SPIN_SCALE) as i32).0;
                (210 * UNIT + swing, 100 * UNIT)
            }
            Kind::Loom => (210 * UNIT, 62 * UNIT),
            Kind::Orrery => (210 * UNIT, 150 * UNIT),
            Kind::Zenith => {
                let swing = orbit(0, 0, 70, (self.drift / SPIN_SCALE) as i32).0;
                (210 * UNIT + swing, 100 * UNIT)
            }
        }
    }

    /// Puts each part where it belongs for the boss's clock.
    fn place_parts(&mut self) {
        let (cx, cy) = self.center();
        let spin = self.orbit_angle();
        match self.kind {
            Kind::Lantern => {
                self.parts[0].place.move_to(cx - 62 * UNIT, cy);
                self.parts[1].place.move_to(cx + 62 * UNIT, cy);
                self.parts[2].place.move_to(cx, cy);
            }
            Kind::Loom => {
                let place = &mut self.parts[0].place;
                place.move_to(place.x, 79 * UNIT);
            }
            Kind::Orrery => {
                for index in 0..3 {
                    let (x, y) = orbit(cx, cy, 58, spin + index * 120 * 16);
                    self.parts[index as usize].place.move_to(x, y);
                }
                self.parts[3].place.move_to(cx, cy);
            }
            Kind::Zenith => {
                self.parts[0].place.move_to(cx - 47 * UNIT, cy + 14 * UNIT);
                self.parts[1].place.move_to(cx + 47 * UNIT, cy + 14 * UNIT);
                self.parts[2].place.move_to(cx, cy + 6 * UNIT);
                self.parts[3].place.move_to(cx, cy - 6 * UNIT);
            }
        }
    }

    /// Decides which parts take bolts and which stop them.
    fn set_stances(&mut self) {
        let open = self.is_open();
        let phase = self.phase;
        let between = self.interlude > 0;
        let kind = self.kind;
        for (index, part) in self.parts.iter_mut().enumerate() {
            part.stance = if !part.is_alive() {
                Stance::Inert
            } else {
                match kind {
                    Kind::Lantern if index == 2 && !open => Stance::Shielded,
                    Kind::Zenith => {
                        let mine = match index {
                            0 | 1 => 0,
                            2 => 1,
                            _ => 2,
                        };
                        if mine == phase && !between { Stance::Open } else { Stance::Inert }
                    }
                    _ => Stance::Open,
                }
            };
        }
        self.plates.clear();
        if kind == Kind::Zenith && phase == 2 && !between {
            let (cx, cy) = self.center();
            let spin = self.orbit_angle();
            for plate in 0..2 {
                for offset in [-20, 0, 20] {
                    let angle = spin + (plate * 180 + offset) * 16;
                    let (x, y) = orbit(cx, cy + 10 * UNIT, 22, angle);
                    self.plates.push(Place::at(x, y));
                }
            }
        }
    }

    /// Moves the boss's parts one step.
    fn glide(&mut self) {
        let percent = i64::from(self.percent);
        match self.kind {
            Kind::Lantern => self.drift += 300 * percent,
            Kind::Loom => {
                let fast = self.parts[0].left * 2 <= self.parts[0].strength;
                let speed = i64::from(per_step(if fast { 180 } else { 90 })) * percent / 100;
                let part = &mut self.parts[0];
                let x = part.place.x + self.direction * speed as i32;
                if !(66 * UNIT..=354 * UNIT).contains(&x) {
                    self.direction = -self.direction;
                }
                part.place.move_to(x.clamp(66 * UNIT, 354 * UNIT), 79 * UNIT);
                return;
            }
            Kind::Orrery => self.spin += 400 * percent,
            Kind::Zenith => {
                self.drift += 250 * percent;
                let lost = i64::from(self.parts[3].strength - self.parts[3].left);
                let total = i64::from(self.parts[3].strength);
                self.spin += 500 * percent * (100 + 150 * lost / total) / 100;
            }
        }
        self.place_parts();
    }

    /// Whether `attacker` may count down now.
    fn is_live(&self, attacker: &Attacker) -> bool {
        let part = &self.parts[attacker.part];
        let calm = self.interlude == 0;
        match (self.kind, attacker.attack) {
            (Kind::Lantern, Attack::Ring) => part.is_alive() && self.is_open(),
            (Kind::Lantern, _) => part.is_alive(),
            (Kind::Loom, _) => part.is_alive(),
            (Kind::Orrery, _) => {
                part.is_alive() && self.parts[..3].iter().any(|moon| !moon.is_alive())
            }
            (Kind::Zenith, _) => {
                let mine = match attacker.part {
                    0 | 1 => 0,
                    2 => 1,
                    _ => 2,
                };
                part.is_alive() && self.phase == mine && calm
            }
        }
    }

    /// Moves the boss one step against a ship whose middle is at
    /// (`ship_x`, `ship_y`), and returns what it launched.
    pub fn step(&mut self, ship_x: i32, ship_y: i32, random: &mut Random) -> Vec<Spawn> {
        self.glide();
        self.advance_phase();
        self.set_stances();
        for part in &mut self.parts {
            part.warning = 0;
        }
        let mut spawns = Vec::new();
        self.run_wave(&mut spawns);
        for index in 0..self.attackers.len() {
            let mut attacker = self.attackers[index].clone();
            if !self.is_live(&attacker) {
                attacker.was_live = false;
                attacker.gap = None;
                self.attackers[index] = attacker;
                continue;
            }
            if !attacker.was_live {
                attacker.was_live = true;
                attacker.countdown = attacker.first;
            }
            attacker.countdown -= 1;
            if attacker.countdown == WARNING_STEPS {
                attacker.next = self.choose(&attacker);
                if attacker.next == Attack::Thread {
                    attacker.gap = Some(60 + 12 * random.below(GAP_PLACES) as i32);
                }
            }
            if attacker.countdown > 0 && attacker.countdown <= WARNING_STEPS {
                self.parts[attacker.part].warning = WARNING_STEPS + 1 - attacker.countdown;
            }
            if attacker.countdown == 0 {
                self.fire(&mut attacker, (ship_x, ship_y), &mut spawns);
                attacker.countdown = attacker.every;
                attacker.gap = None;
                attacker.fired += 1;
            }
            self.attackers[index] = attacker;
        }
        spawns
    }

    /// What `attacker` fires next: the Loom's shuttle sends Darts with
    /// every second volley once it is down to half its strength, and the
    /// Zenith's core alternates its ring and its threes.
    fn choose(&self, attacker: &Attacker) -> Attack {
        let part = &self.parts[attacker.part];
        match self.kind {
            Kind::Loom if attacker.fired % 2 == 1 && part.left * 2 <= part.strength => {
                Attack::Darts
            }
            Kind::Zenith if attacker.part == 3 && attacker.fired % 2 == 1 => Attack::Threes,
            _ => attacker.attack,
        }
    }

    /// Ends a part's turn in the Zenith's fight and starts the wait before
    /// the next.
    fn advance_phase(&mut self) {
        if self.kind != Kind::Zenith {
            return;
        }
        if self.interlude > 0 {
            self.interlude -= 1;
            return;
        }
        let range = match self.phase {
            0 => 0..2,
            1 => 2..3,
            _ => return,
        };
        if self.parts[range].iter().all(|part| !part.is_alive()) {
            self.phase += 1;
            self.interlude = INTERLUDE_STEPS;
            let lead = if self.phase == 1 { 2 } else { 3 };
            self.wave = Some((lead, WAVE_AFTER));
        }
    }

    /// Runs the Zenith's wave of Darts between its parts: the next part
    /// brightens for [`WARNING_STEPS`] and then the Darts fly in.
    fn run_wave(&mut self, spawns: &mut Vec<Spawn>) {
        let Some((lead, countdown)) = self.wave else { return };
        let countdown = countdown - 1;
        self.wave = (countdown > 0).then_some((lead, countdown));
        if countdown <= WARNING_STEPS && countdown > 0 {
            self.parts[lead].warning = WARNING_STEPS + 1 - countdown;
        }
        if countdown == 0 {
            let (cx, _) = self.center();
            for (offset, side) in [(-90, -1), (-30, -1), (30, 1), (90, 1)] {
                spawns.push(Spawn::Dart { x: cx + offset * UNIT, y: 30 * UNIT, side });
            }
        }
    }

    /// Launches the volley of `attacker` at a ship at `ship`.
    fn fire(&mut self, attacker: &mut Attacker, ship: (i32, i32), spawns: &mut Vec<Spawn>) {
        let part = &self.parts[attacker.part];
        let (x, y) = (part.place.x, part.place.y);
        match attacker.next {
            Attack::Pair => {
                let below = y + part.half.h;
                let aimed = Shot::aimed(x, below, ship.0, ship.1, PAIR_SPEED);
                for side in [-6, 6] {
                    let place = Place::at(x + side * UNIT, below);
                    spawns.push(Spawn::Shot(Shot { place, ..aimed }));
                }
            }
            Attack::Ring => {
                for shot in 0..8 {
                    let degrees = self.ring_turn + shot * 45;
                    spawns.push(Spawn::Shot(Shot::at_angle(x, y, degrees, RING_SPEED)));
                }
                self.ring_turn = (self.ring_turn + RING_TURN) % 360;
            }
            Attack::Thread => {
                let gap = attacker.gap.expect("a thread's gap is chosen with its warning");
                let row = if self.kind == Kind::Loom { 90 * UNIT } else { y + 10 * UNIT };
                spawns.extend(thread_row(row, gap));
            }
            Attack::Darts => {
                spawns.push(Spawn::Dart { x: x - 20 * UNIT, y, side: -1 });
                spawns.push(Spawn::Dart { x: x + 20 * UNIT, y, side: 1 });
            }
            Attack::Threes => {
                let origins: Vec<(i32, i32)> = if self.kind == Kind::Orrery {
                    (0..3)
                        .filter(|&moon| !self.parts[moon].is_alive())
                        .map(|moon| {
                            let (cx, cy) = self.center();
                            orbit(cx, cy, 58, self.orbit_angle() + moon as i32 * 120 * 16)
                        })
                        .collect()
                } else {
                    vec![(x, y + part.half.h)]
                };
                for (from_x, from_y) in origins {
                    for across in [-30, 0, 30] {
                        let target = ship.0 + across * UNIT;
                        spawns.push(Spawn::Shot(Shot::aimed(
                            from_x,
                            from_y,
                            target,
                            ship.1,
                            THREES_SPEED,
                        )));
                    }
                }
            }
        }
    }

    /// Lets a bolt of the ship meet the boss. Parts and plates stop a
    /// bolt in the order they are listed.
    pub fn strike(&mut self, bolt: &Bolt) -> Option<Strike> {
        for plate in &self.plates {
            let half = Half::of(12, 12);
            if overlap(bolt.place.x, bolt.place.y, BOLT, plate.x, plate.y, half) {
                return Some(Strike::Absorbed);
            }
        }
        for (index, part) in self.parts.iter_mut().enumerate() {
            if part.stance == Stance::Inert {
                continue;
            }
            let (px, py) = (part.place.x, part.place.y);
            if !overlap(bolt.place.x, bolt.place.y, BOLT, px, py, part.half) {
                continue;
            }
            if part.stance == Stance::Shielded {
                return Some(Strike::Absorbed);
            }
            part.left -= 1;
            let lost = part.left == 0;
            if lost {
                part.stance = Stance::Inert;
            }
            return Some(Strike::Part { index, lost });
        }
        None
    }
}

/// The row of shots a thread lays down at `row` (256ths of a unit from
/// the top), with a gap around `gap` units across.
pub fn thread_row(row: i32, gap: i32) -> Vec<Spawn> {
    (0..)
        .map(|k| THREAD_SPACING / 2 + THREAD_SPACING * k)
        .take_while(|&x| x < FIELD_WIDTH)
        .filter(|&x| (x - gap).abs() >= GAP_HALF)
        .map(|x| Spawn::Shot(Shot::at_angle(x * UNIT, row, 0, THREAD_SPEED)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{FIELD_WIDTH, MOST_STEP, SHIP_WIDTH, SHIP_Y};

    const SHIP: (i32, i32) = (210 * UNIT, SHIP_Y * UNIT);

    fn defeat(boss: &mut Boss, part: usize) {
        boss.parts[part].left = 0;
    }

    /// Steps `boss` `steps` times against a ship in the middle, checking
    /// every warning on the way, and returns the steps that launched
    /// something with what they launched.
    fn drive(boss: &mut Boss, steps: u32, random: &mut Random) -> Vec<(u32, Vec<Spawn>)> {
        let mut launched = Vec::new();
        let mut before: Vec<u32> = boss.parts.iter().map(|part| part.warning).collect();
        let mut run = before.clone();
        for step in 0..steps {
            let spawns = boss.step(SHIP.0, SHIP.1, random);
            for (index, part) in boss.parts.iter().enumerate() {
                assert!(
                    part.warning == 0 || part.warning == before[index] + 1,
                    "step {step}: the warning of {} jumps from {} to {}",
                    part.name,
                    before[index],
                    part.warning
                );
            }
            if !spawns.is_empty() {
                let warned = (0..run.len())
                    .any(|index| before[index] == WARNING_STEPS && run[index] == WARNING_STEPS);
                assert!(warned, "step {step}: an attack came without its 120 steps of warning");
                launched.push((step, spawns));
            }
            for (index, part) in boss.parts.iter().enumerate() {
                run[index] = if part.warning > 0 { run[index] + 1 } else { 0 };
                before[index] = part.warning;
            }
        }
        launched
    }

    fn shots(spawns: &[Spawn]) -> Vec<Shot> {
        spawns
            .iter()
            .filter_map(|spawn| if let Spawn::Shot(shot) = spawn { Some(*shot) } else { None })
            .collect()
    }

    fn kind_of(launched: &[(u32, Vec<Spawn>)]) -> (usize, usize) {
        let all: Vec<&Spawn> = launched.iter().flat_map(|(_, spawns)| spawns).collect();
        let darts = all.iter().filter(|spawn| matches!(spawn, Spawn::Dart { .. })).count();
        (all.len() - darts, darts)
    }

    #[test]
    fn each_part_has_the_strength_and_the_points_of_the_design() {
        let strengths = |kind| -> Vec<u32> {
            Boss::new(kind, 0).parts().iter().map(|part| part.strength).collect()
        };
        assert_eq!(strengths(Kind::Lantern), [12, 12, 30]);
        assert_eq!(strengths(Kind::Loom), [40]);
        assert_eq!(strengths(Kind::Orrery), [10, 10, 10, 45]);
        assert_eq!(strengths(Kind::Zenith), [15, 15, 30, 40]);
        assert_eq!(POINTS_PER_PART, 500);
        let points: Vec<u32> = Kind::ALL.iter().map(|kind| kind.points()).collect();
        assert_eq!(points, [3_000, 5_000, 7_000, 10_000]);
        assert_eq!(FLAWLESS_POINTS, 2_000);
        let stages: Vec<u32> = Kind::ALL.iter().map(|kind| kind.stage()).collect();
        assert_eq!(stages, [5, 10, 15, 20]);
        for kind in Kind::ALL {
            let boss = Boss::new(kind, 0);
            assert_eq!(boss.left(), boss.total());
            assert_eq!(*boss.notches().last().unwrap(), boss.total());
            assert_eq!(boss.notches().len(), boss.parts().len());
        }
    }

    #[test]
    fn a_harder_round_makes_the_parts_a_quarter_stronger_for_each_step() {
        for kind in Kind::ALL {
            let first = Boss::new(kind, 0);
            let second = Boss::new(kind, 1);
            let third = Boss::new(kind, 2);
            let after = Boss::new(kind, 7);
            for index in 0..first.parts().len() {
                let base = first.parts()[index].strength;
                assert_eq!(second.parts()[index].strength, (base * 125).div_ceil(100));
                assert_eq!(third.parts()[index].strength, (base * 150).div_ceil(100));
                assert_eq!(after.parts()[index].strength, third.parts()[index].strength);
            }
        }
        assert_eq!(Boss::new(Kind::Loom, 1).total(), 50);
        assert_eq!(Boss::new(Kind::Loom, 2).total(), 60);
    }

    #[test]
    fn the_lantern_fires_aimed_pairs_from_its_pods_and_rings_once_they_are_gone() {
        let mut random = Random::seeded(3);
        let mut boss = Boss::new(Kind::Lantern, 0);
        let early = drive(&mut boss, 3_000, &mut random);
        assert!(early.len() >= 4);
        for (_, spawns) in &early {
            assert_eq!(spawns.len(), 2, "a pair");
            let pair = shots(spawns);
            assert_eq!(pair[0].vy, pair[1].vy);
            assert_eq!(pair[0].vx, pair[1].vx);
            assert!(pair[0].vy > 0);
        }
        defeat(&mut boss, 0);
        defeat(&mut boss, 1);
        assert!(boss.is_open());
        let later = drive(&mut boss, 3_000, &mut random);
        assert!(later.len() >= 3);
        for (_, spawns) in &later {
            assert_eq!(spawns.len(), 8, "a ring of eight");
        }
        let first = shots(&later[0].1);
        let second = shots(&later[1].1);
        assert_ne!(first[0].vx, second[0].vx, "each ring is turned from the last");
    }

    #[test]
    fn the_lantern_pods_fire_in_turn_not_together() {
        let mut random = Random::seeded(4);
        let mut boss = Boss::new(Kind::Lantern, 0);
        let mut turns = Vec::new();
        let mut before = [0_u32; 3];
        let mut last = 0;
        for step in 0..4_000_u32 {
            let spawns = boss.step(SHIP.0, SHIP.1, &mut random);
            if !spawns.is_empty() {
                let pod = (0..2).find(|&index| before[index] == WARNING_STEPS);
                turns.push(pod.expect("a pair comes from a pod"));
                assert!(step - last >= 100);
                last = step;
            }
            for (index, part) in boss.parts().iter().enumerate() {
                before[index] = part.warning;
            }
        }
        assert!(turns.len() >= 6);
        assert!(turns.windows(2).all(|pair| pair[0] != pair[1]), "{turns:?}");
    }

    #[test]
    fn the_lamp_stops_bolts_until_both_pods_are_gone() {
        let mut random = Random::seeded(1);
        let mut boss = Boss::new(Kind::Lantern, 0);
        boss.step(SHIP.0, SHIP.1, &mut random);
        let lamp = boss.parts()[2].place;
        let bolt = Bolt::fired(lamp.x, lamp.y, 0, 0);
        assert_eq!(boss.strike(&bolt), Some(Strike::Absorbed));
        assert_eq!(boss.parts()[2].left, 30);
        let pod = boss.parts()[0].place;
        let bolt = Bolt::fired(pod.x, pod.y, 0, 0);
        assert_eq!(boss.strike(&bolt), Some(Strike::Part { index: 0, lost: false }));
        assert_eq!(boss.parts()[0].left, 11);
        defeat(&mut boss, 0);
        defeat(&mut boss, 1);
        boss.step(SHIP.0, SHIP.1, &mut random);
        let lamp = boss.parts()[2].place;
        let bolt = Bolt::fired(lamp.x, lamp.y, 0, 0);
        assert_eq!(boss.strike(&bolt), Some(Strike::Part { index: 2, lost: false }));
    }

    #[test]
    fn a_bolt_that_misses_every_part_passes_and_the_last_hit_loses_the_part() {
        let mut random = Random::seeded(1);
        let mut boss = Boss::new(Kind::Loom, 0);
        boss.step(SHIP.0, SHIP.1, &mut random);
        let shuttle = boss.parts()[0].place;
        assert_eq!(boss.strike(&Bolt::fired(shuttle.x, shuttle.y + 40 * UNIT, 0, 0)), None);
        boss.parts[0].left = 1;
        let bolt = Bolt::fired(shuttle.x, shuttle.y, 0, 0);
        assert_eq!(boss.strike(&bolt), Some(Strike::Part { index: 0, lost: true }));
        assert!(boss.is_beaten());
        assert_eq!(boss.strike(&bolt), None, "a part that is gone takes no more");
    }

    #[test]
    fn the_loom_lays_threads_with_a_marked_gap_and_darts_from_half_strength() {
        let mut random = Random::seeded(9);
        let mut boss = Boss::new(Kind::Loom, 0);
        let mut marked = 0;
        let mut rows = Vec::new();
        for step in 0..6_000_u32 {
            let spawns = boss.step(SHIP.0, SHIP.1, &mut random);
            let marks = boss.marks();
            assert!(marks.len() <= 1);
            if let Some(mark) = marks.first() {
                marked += 1;
                assert!(mark.warning >= 1 && mark.warning <= WARNING_STEPS);
                assert_eq!(mark.to - mark.from, 2 * MARK_HALF);
            }
            if !spawns.is_empty() {
                let row = shots(&spawns);
                assert!(row.len() >= 10, "a row of shots, not {}", row.len());
                assert!(spawns.iter().all(|spawn| matches!(spawn, Spawn::Shot(_))));
                rows.push((step, row));
            }
        }
        assert!(rows.len() >= 3);
        assert!(marked >= 3 * WARNING_STEPS);
        boss.parts[0].left = 20;
        let later = drive(&mut boss, 6_000, &mut random);
        let (_, darts) = kind_of(&later);
        assert!(darts >= 2 && darts % 2 == 0, "pairs of Darts");
    }

    #[test]
    fn a_mark_is_where_the_gap_is_when_the_row_falls() {
        let mut random = Random::seeded(5);
        let mut boss = Boss::new(Kind::Loom, 0);
        let mut last_mark = None;
        let mut checked = 0;
        for _ in 0..8_000 {
            let spawns = boss.step(SHIP.0, SHIP.1, &mut random);
            if let Some(mark) = boss.marks().first() {
                last_mark = Some(*mark);
            }
            let row = shots(&spawns);
            if row.is_empty() {
                continue;
            }
            let mark = last_mark.expect("a row came with no mark");
            let middle = (mark.from + mark.to) / 2;
            for shot in &row {
                let x = shot.place.x / UNIT;
                assert!(x < mark.from || x > mark.to, "a shot in the marked column");
            }
            let free: Vec<i32> = row.iter().map(|shot| shot.place.x / UNIT).collect();
            assert!(!free.iter().any(|&x| (x - middle).abs() < GAP_HALF));
            checked += 1;
        }
        assert!(checked >= 3);
    }

    #[test]
    fn every_threads_gap_is_wide_enough_for_the_ship_with_room_to_spare() {
        for gap in (60..=360).step_by(12) {
            let row = thread_row(90 * UNIT, gap);
            let mut xs: Vec<i32> =
                row.iter().map(|spawn| shots(&[*spawn])[0].place.x / UNIT).collect();
            xs.sort_unstable();
            let mut spans = vec![xs[0], FIELD_WIDTH - xs[xs.len() - 1]];
            spans.extend(xs.windows(2).map(|pair| pair[1] - pair[0]));
            let widest = spans.iter().max().copied().unwrap_or(0);
            let free = widest - crate::world::SHOT_SHAPE.w * 2 / UNIT;
            assert!(free >= 2 * SHIP_WIDTH, "gap at {gap}: {free} units clear");
            let spacing = xs.windows(2).filter(|pair| pair[1] - pair[0] == THREAD_SPACING).count();
            assert!(spacing >= 10, "the rest of the row stays a row");
            assert!(
                spans.iter().filter(|&&span| span > THREAD_SPACING).count() <= 3,
                "one gap only"
            );
        }
    }

    #[test]
    fn the_shuttle_runs_along_its_frame_and_faster_from_half_strength() {
        let mut random = Random::seeded(1);
        let mut boss = Boss::new(Kind::Loom, 0);
        let (mut least, mut most) = (i32::MAX, i32::MIN);
        for _ in 0..4_000 {
            boss.step(SHIP.0, SHIP.1, &mut random);
            let x = boss.parts()[0].place.x;
            least = least.min(x);
            most = most.max(x);
        }
        assert!(least >= 66 * UNIT && most <= 354 * UNIT);
        assert!(most - least > 200 * UNIT, "it runs most of the frame");
        let slow = boss.parts()[0].place.last_move();
        boss.parts[0].left = 10;
        boss.step(SHIP.0, SHIP.1, &mut random);
        let fast = boss.parts()[0].place.last_move();
        assert_eq!(fast, 2 * slow);
    }

    #[test]
    fn the_orrerys_moons_stop_bolts_and_each_lost_moon_adds_an_aimed_three() {
        let mut random = Random::seeded(2);
        let mut boss = Boss::new(Kind::Orrery, 0);
        assert!(drive(&mut boss, 2_000, &mut random).is_empty(), "no gap, no shot");
        let moon = boss.parts()[1].place;
        let bolt = Bolt::fired(moon.x, moon.y, 0, 0);
        assert_eq!(boss.strike(&bolt), Some(Strike::Part { index: 1, lost: false }));
        defeat(&mut boss, 0);
        let one_gap = drive(&mut boss, 2_000, &mut random);
        assert!(!one_gap.is_empty());
        for (_, spawns) in &one_gap {
            assert_eq!(spawns.len(), 3);
        }
        defeat(&mut boss, 1);
        let two_gaps = drive(&mut boss, 2_000, &mut random);
        for (_, spawns) in &two_gaps {
            assert_eq!(spawns.len(), 6);
        }
        let from_gap = shots(&two_gaps[0].1);
        let moons: Vec<_> = [0, 1].iter().map(|&index| boss.parts()[index].place).collect();
        assert!(moons.len() == 2 && from_gap.len() == 6);
    }

    #[test]
    fn the_orrerys_moons_circle_and_the_core_takes_hits_between_them() {
        let mut random = Random::seeded(2);
        let mut boss = Boss::new(Kind::Orrery, 0);
        boss.step(SHIP.0, SHIP.1, &mut random);
        let start = boss.parts()[0].place;
        for _ in 0..720 {
            boss.step(SHIP.0, SHIP.1, &mut random);
        }
        let later = boss.parts()[0].place;
        assert_ne!((start.x, start.y), (later.x, later.y));
        let core = boss.parts()[3].place;
        let (dx, dy) = (i64::from(later.x - core.x), i64::from(later.y - core.y));
        assert!(
            ((dx * dx + dy * dy).isqrt() - i64::from(58 * UNIT)).abs() <= 2,
            "moons keep their ring"
        );
        let straight = Bolt::fired(core.x, core.y + 20 * UNIT, 0, 0);
        let mut free = boss.clone();
        for index in 0..3 {
            defeat(&mut free, index);
        }
        free.step(SHIP.0, SHIP.1, &mut random);
        assert_eq!(free.strike(&straight), Some(Strike::Part { index: 3, lost: false }));
    }

    #[test]
    fn the_zenith_fights_wings_then_crossbar_then_core_with_darts_between() {
        let mut random = Random::seeded(6);
        let mut boss = Boss::new(Kind::Zenith, 0);
        let wings = drive(&mut boss, 3_000, &mut random);
        assert!(!wings.is_empty());
        assert!(wings.iter().all(|(_, spawns)| spawns.len() == 2), "aimed pairs");
        let bolt_at = |boss: &Boss, index: usize| {
            let place = boss.parts()[index].place;
            Bolt::fired(place.x, place.y, 0, 0)
        };
        assert_eq!(boss.strike(&bolt_at(&boss, 2)), None, "the crossbar waits its turn");
        assert_eq!(boss.strike(&bolt_at(&boss, 3)), None, "so does the core");
        assert!(matches!(boss.strike(&bolt_at(&boss, 0)), Some(Strike::Part { index: 0, .. })));
        defeat(&mut boss, 0);
        defeat(&mut boss, 1);
        let between = drive(&mut boss, 400, &mut random);
        assert!(boss.is_between_parts() || boss.phase() == 1);
        assert_eq!(boss.phase(), 1);
        let (shots_between, darts) = kind_of(&between);
        assert_eq!((shots_between, darts), (0, 4), "a wave of four Darts and nothing else");
        let bars = drive(&mut boss, 4_000, &mut random);
        assert!(!bars.is_empty());
        assert!(bars.iter().all(|(_, spawns)| spawns.len() >= 10), "threads");
        defeat(&mut boss, 2);
        let between = drive(&mut boss, 500, &mut random);
        assert_eq!(kind_of(&between).1, 4);
        assert_eq!(boss.phase(), 2);
        let core = drive(&mut boss, 4_000, &mut random);
        let sizes: Vec<usize> = core.iter().map(|(_, spawns)| spawns.len()).collect();
        assert!(sizes.contains(&8) && sizes.contains(&3), "rings and threes: {sizes:?}");
        defeat(&mut boss, 3);
        assert!(boss.is_beaten());
    }

    #[test]
    fn the_zenith_core_is_shielded_by_two_plates_that_speed_up_as_it_weakens() {
        let mut random = Random::seeded(6);
        let mut boss = Boss::new(Kind::Zenith, 0);
        for index in 0..3 {
            defeat(&mut boss, index);
        }
        boss.phase = 2;
        boss.step(SHIP.0, SHIP.1, &mut random);
        assert_eq!(boss.plates().len(), 6, "two plates of three blocks");
        let blocked = boss.plates().iter().filter(|plate| {
            let bolt = Bolt::fired(plate.x, plate.y, 0, 0);
            let mut copy = boss.clone();
            copy.strike(&bolt) == Some(Strike::Absorbed)
        });
        assert_eq!(blocked.count(), 6);
        let turn = |boss: &mut Boss, random: &mut Random| {
            let before = boss.spin();
            for _ in 0..60 {
                boss.step(SHIP.0, SHIP.1, random);
            }
            boss.spin() - before
        };
        let whole = turn(&mut boss.clone(), &mut random);
        boss.parts[3].left = 4;
        let weak = turn(&mut boss, &mut random);
        assert!(weak > whole * 2, "{weak} against {whole}");
    }

    #[test]
    fn a_harder_round_attacks_more_often_but_never_without_the_warning() {
        let count = |step| {
            let mut random = Random::seeded(8);
            let mut boss = Boss::new(Kind::Lantern, step);
            drive(&mut boss, 6_000, &mut random).len()
        };
        let (first, second, third) = (count(0), count(1), count(2));
        assert!(first < second && second < third, "{first} {second} {third}");
        for kind in Kind::ALL {
            let mut boss = Boss::new(kind, 2);
            for attacker in &boss.attackers {
                assert!(attacker.every >= WARNING_STEPS + MIN_IDLE);
                assert!(attacker.first > WARNING_STEPS);
            }
            boss.step(SHIP.0, SHIP.1, &mut Random::seeded(1));
        }
    }

    #[test]
    fn every_attack_of_every_boss_is_warned_half_a_second_ahead_at_every_step() {
        for step in 0..=2 {
            for kind in Kind::ALL {
                let mut random = Random::seeded(11);
                let mut boss = Boss::new(kind, step);
                let mut seen = 0;
                let mut count = 0;
                let parts = boss.parts.len();
                for stage in 0..=parts {
                    count += drive(&mut boss, 3_500, &mut random).len();
                    seen += 1;
                    if stage < parts {
                        let next = stage.min(parts - 1);
                        let all_before = boss.is_open();
                        defeat(&mut boss, next);
                        let _ = all_before;
                    }
                }
                assert!(count > 0 && seen == parts + 1, "{kind:?} step {step}");
            }
        }
    }

    #[test]
    fn nothing_a_boss_does_moves_more_than_five_units_in_a_step_at_the_top_step() {
        for kind in Kind::ALL {
            let mut random = Random::seeded(13);
            let mut boss = Boss::new(kind, 2);
            for stage in 0..=boss.parts.len() {
                for _ in 0..3_000 {
                    for spawn in boss.step(SHIP.0, SHIP.1, &mut random) {
                        if let Spawn::Shot(shot) = spawn {
                            assert!(shot.vx.abs() <= MOST_STEP && shot.vy.abs() <= MOST_STEP);
                        }
                    }
                    for part in boss.parts() {
                        assert!(part.place.last_move() <= MOST_STEP, "{kind:?} {}", part.name);
                    }
                    for plate in boss.plates() {
                        assert!(plate.x > 0);
                    }
                }
                if stage < boss.parts.len() {
                    defeat(&mut boss, stage);
                }
            }
        }
        for speed in [PAIR_SPEED, RING_SPEED, THREAD_SPEED, THREES_SPEED] {
            assert!(per_step(speed * 3 / 2) <= MOST_STEP);
        }
    }

    #[test]
    fn every_boss_part_lies_inside_the_field() {
        for kind in Kind::ALL {
            let mut random = Random::seeded(1);
            let mut boss = Boss::new(kind, 2);
            for _ in 0..6_000 {
                boss.step(SHIP.0, SHIP.1, &mut random);
                for part in boss.parts() {
                    let (x, y) = (part.place.x, part.place.y);
                    assert!(
                        x - part.half.w >= 0 && x + part.half.w <= FIELD_WIDTH * UNIT,
                        "{}",
                        part.name
                    );
                    assert!(y - part.half.h >= 0 && y + part.half.h <= 260 * UNIT, "{}", part.name);
                }
            }
        }
    }

    #[test]
    fn a_boss_is_named_and_found_by_the_word_of_its_stage_file() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_word(kind.word()), Some(kind));
            assert!(kind.name().starts_with("The "));
        }
        assert_eq!(Kind::from_word("giant"), None);
    }

    #[test]
    fn the_same_seed_gives_the_same_fight() {
        let fight = |seed| {
            let mut random = Random::seeded(seed);
            let mut boss = Boss::new(Kind::Loom, 0);
            drive(&mut boss, 5_000, &mut random)
                .iter()
                .map(|(step, spawns)| {
                    (*step, shots(spawns).iter().map(|shot| shot.place.x).collect::<Vec<_>>())
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(fight(4), fight(4));
        assert_ne!(fight(4), fight(5));
    }
}
