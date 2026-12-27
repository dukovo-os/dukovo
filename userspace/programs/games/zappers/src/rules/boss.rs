// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The four bosses: their parts, what can be hit now, and how they attack.
//!
//! Each shows what comes. Whatever will fire brightens for half a second, a
//! thread's gap is marked before the row falls, and the Orrery's core
//! brightens before its rings open the way to it. A boss's strength is that
//! of its parts, of which those that are not open yet stop the ship's bolts.

mod lantern;
mod loom;
mod orrery;
mod zenith;

use serde::{Deserialize, Serialize};

use super::place::{Place, Turn, meet};
use super::shot::{Gun, WARNING};
use super::sky::{GAP, Sky};
use super::{MIDDLE, OPENING, WIDTH};
use crate::rules::choice::Press;

/// A boss.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Boss {
    /// A lamp between two pods, on stage 5.
    Lantern,
    /// A frame in which a shuttle runs, on stage 10.
    Loom,
    /// A core in three turning rings, on stage 15.
    Orrery,
    /// The tallest craft, on stage 20: wings, a crossbar and a core.
    Zenith,
}

impl Boss {
    /// The points for the whole of it.
    #[must_use]
    pub fn worth(self) -> u32 {
        match self {
            Boss::Lantern => 3_000,
            Boss::Loom => 5_000,
            Boss::Orrery => 7_000,
            Boss::Zenith => 10_000,
        }
    }

    /// Its parts, in the order in which they can be shot away, and the hits
    /// each takes in the first round. It is beaten with the last.
    fn parts(self) -> &'static [(Part, u32)] {
        match self {
            Boss::Lantern => &[(Part::LeftPod, 12), (Part::RightPod, 12), (Part::Lamp, 30)],
            Boss::Loom => &[(Part::Shuttle, 40)],
            Boss::Orrery => &[
                (Part::OuterMoon, 10),
                (Part::MiddleMoon, 10),
                (Part::InnerMoon, 10),
                (Part::Core, 45),
            ],
            Boss::Zenith => &[
                (Part::LeftWing, 15),
                (Part::RightWing, 15),
                (Part::Crossbar, 30),
                (Part::Core, 40),
            ],
        }
    }

    /// Where the middle of it hangs `steps` after its fight began.
    fn place(self, steps: u32) -> Place {
        let (middle, sways, tenths) = match self {
            Boss::Lantern => (Place::units(240, 130), 90, 120),
            Boss::Loom => (Place::units(240, 100), 0, 10),
            Boss::Orrery => (Place::units(240, 165), 36, 160),
            Boss::Zenith => (Place::units(240, 125), 56, 140),
        };
        let sine = Turn::round_in(tenths).times(steps).sine();
        Place { x: middle.x + ((sine * sways) >> (Turn::BITS - 8)), ..middle }
    }
}

/// A part of a boss.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    /// The Lantern's pod on the left.
    LeftPod,
    /// Its pod on the right.
    RightPod,
    /// The lamp itself, shut until both pods are gone.
    Lamp,
    /// The Loom's shuttle.
    Shuttle,
    /// The moon on the Orrery's outer ring.
    OuterMoon,
    /// That on its middle ring.
    MiddleMoon,
    /// That on its inner ring.
    InnerMoon,
    /// The core of the Orrery or of the Zenith.
    Core,
    /// The Zenith's turret on the left wing.
    LeftWing,
    /// That on its right wing.
    RightWing,
    /// Its crossbar, shut until both wings are gone.
    Crossbar,
}

/// The shape in which a part is hit, in units from its middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A disc of this radius.
    Round(i32),
    /// A bar that reaches so far to each side, and so far up and down.
    Bar(i32, i32),
}

impl Part {
    /// The shape in which it is hit.
    #[must_use]
    pub fn shape(self) -> Shape {
        match self {
            Part::LeftPod | Part::RightPod => Shape::Round(22),
            Part::Lamp => Shape::Round(50),
            Part::Shuttle => Shape::Bar(42, 16),
            Part::OuterMoon | Part::MiddleMoon | Part::InnerMoon => Shape::Round(12),
            Part::Core => Shape::Round(24),
            Part::LeftWing | Part::RightWing => Shape::Round(26),
            Part::Crossbar => Shape::Bar(74, 10),
        }
    }
}

/// A part in a fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Piece {
    pub(crate) part: Part,
    pub(crate) before: Place,
    pub(crate) place: Place,
    /// The hits it still takes, of `of`.
    pub(crate) left: u16,
    pub(crate) of: u16,
    pub(crate) gun: Gun,
}

/// A ring that turns round a core and stops bolts but at its gaps, which are
/// at even distances.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ring {
    /// Its radius in units.
    pub(crate) radius: i32,
    pub(crate) gaps: u8,
    /// The width of a gap, in degrees.
    pub(crate) gap: u8,
    /// How far the middle of its first gap is from straight down.
    pub(crate) turned: Turn,
    /// How far it turns in a step.
    pub(crate) by: Turn,
    /// Whether it stands once a gap has come to the foot, and whether it
    /// does.
    pub(crate) stops: bool,
    pub(crate) stands: bool,
}

impl Ring {
    fn new(radius: i32, gaps: u8, gap: u8, by: Turn) -> Ring {
        Ring { radius, gaps, gap, turned: Turn::default(), by, stops: false, stands: false }
    }

    fn turn(&mut self) {
        if self.stands {
            return;
        }
        let from = self.past_gap(self.turned);
        self.turned = self.turned + self.by;
        // Past the foot is past the end of a gap's share of the ring, for
        // both ways round.
        if self.stops && from.abs_diff(self.past_gap(self.turned)) > self.share() / 2 {
            self.turned = Turn::default();
            self.stands = true;
        }
    }

    /// The part of a full turn from one gap to the next.
    fn share(&self) -> u32 {
        // 2³² is no multiple of 3, and what is left over is no pixel wide.
        u32::MAX / u32::from(self.gaps)
    }

    /// How far a turn is past the gap before it.
    fn past_gap(&self, turned: Turn) -> u32 {
        turned.0 % self.share()
    }

    /// How far the middle of each gap is from straight down, with the ring
    /// `turned` so far.
    pub(crate) fn middles(&self, turned: Turn) -> impl Iterator<Item = Turn> {
        let share = Turn(self.share());
        (0..u32::from(self.gaps)).map(move |number| turned + share.times(number))
    }

    /// Whether the way from its middle to `at` leads through a gap, with the
    /// ring `turned` so far.
    fn is_open(&self, at: Place, turned: Turn) -> bool {
        let far = i64::from(at.length());
        let half = i64::from(Turn::degrees(i32::from(self.gap) / 2).cosine());
        self.middles(turned).any(|gap| {
            let (x, y) = (i64::from(gap.sine()), i64::from(gap.cosine()));
            i64::from(at.x) * x + i64::from(at.y) * y >= far * half
        })
    }

    /// Whether it stops what goes from one place to another, both from its
    /// middle.
    fn is_hit(&self, from: Place, to: Place) -> bool {
        let radius = i64::from(self.radius * Place::UNIT).pow(2);
        let crosses = (from.square() > radius) != (to.square() > radius);
        crosses && !self.is_open(to, self.turned)
    }

    /// Whether a bolt that goes straight up `aside` of its middle comes
    /// through a gap in it, once it has turned for `steps` more.
    fn lets_in(&self, aside: i32, steps: u32) -> bool {
        let radius = self.radius * Place::UNIT;
        let down = (i64::from(radius).pow(2) - i64::from(aside).pow(2)).isqrt() as i32;
        let turned = if self.stands { self.turned } else { self.turned + self.by.times(steps) };
        self.is_open(Place { x: aside, y: down }, turned)
    }
}

/// A thread that is about to fall: where its gap will be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Thread {
    pub(crate) gap: i32,
    pub(crate) gun: Gun,
}

/// What a bolt met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Met {
    /// The piece of this number, which takes the hit.
    Piece(usize),
    /// What is shut, or a ring.
    Shut,
}

/// A fight with a boss.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Fight {
    pub(crate) boss: Boss,
    /// The steps since it began, which is while the stage's card shows.
    pub(crate) steps: u32,
    pub(crate) pieces: Vec<Piece>,
    pub(crate) rings: Vec<Ring>,
    pub(crate) thread: Option<Thread>,
    /// How far the shuttle is from the middle of its frame, and whether it
    /// runs to the right.
    pub(crate) shuttle: i32,
    pub(crate) to_right: bool,
    /// The attacks made with rings of shots, of which each is turned a
    /// little from the one before; counted up to [`RINGS`] and round again.
    pub(crate) turns: u8,
    /// The steps for which the Orrery's core rests once it has fired.
    pub(crate) rests: u16,
    /// The Darts still to come with it, and the steps until the next.
    pub(crate) darts: u8,
    pub(crate) next_dart: u16,
    /// Whether the wave of Darts after the wings and after the crossbar was
    /// sent.
    pub(crate) waves: u8,
}

impl Fight {
    pub(crate) fn new(boss: Boss, press: Press) -> Fight {
        let piece = |&(part, hits): &(Part, u32)| {
            let of = press.strength(hits);
            Piece {
                part,
                before: Place::default(),
                place: Place::default(),
                left: of,
                of,
                gun: Gun::default(),
            }
        };
        let mut fight = Fight {
            boss,
            steps: 0,
            pieces: boss.parts().iter().map(piece).collect(),
            rings: match boss {
                Boss::Orrery => orrery::rings(),
                Boss::Zenith => zenith::plates(),
                Boss::Lantern | Boss::Loom => Vec::new(),
            },
            thread: None,
            shuttle: 0,
            to_right: true,
            turns: 0,
            rests: 0,
            darts: 0,
            next_dart: 0,
            waves: 0,
        };
        fight.move_pieces();
        fight.pieces.iter_mut().for_each(|piece| piece.before = piece.place);
        fight
    }

    /// Where the middle of the boss is. It comes down from above the field
    /// while the stage's card shows.
    pub(crate) fn middle(&self) -> Place {
        self.middle_at(self.steps)
    }

    /// Where its middle is `steps` after it began.
    pub(crate) fn middle_at(&self, steps: u32) -> Place {
        let left = i64::from(OPENING.saturating_sub(steps));
        // Slower the nearer it is, by the square of the time left.
        let above = i64::from(300 * Place::UNIT) * left * left / i64::from(OPENING).pow(2);
        let place = self.boss.place(steps.saturating_sub(OPENING));
        Place { y: place.y - above as i32, ..place }
    }

    /// Whether it is beaten.
    pub(crate) fn is_over(&self) -> bool {
        self.pieces.last().is_none_or(|piece| piece.left == 0)
    }

    fn is_gone(&self, part: Part) -> bool {
        self.pieces.iter().any(|piece| piece.part == part && piece.left == 0)
    }

    /// Whether the piece can be hurt now.
    pub(crate) fn is_open(&self, piece: &Piece) -> bool {
        piece.left > 0
            && match piece.part {
                Part::Lamp => self.is_gone(Part::LeftPod) && self.is_gone(Part::RightPod),
                Part::Crossbar => self.wings_are_gone() && self.darts == 0,
                Part::Core if self.boss == Boss::Zenith => {
                    self.is_gone(Part::Crossbar) && self.darts == 0
                }
                _ => true,
            }
    }

    fn wings_are_gone(&self) -> bool {
        self.is_gone(Part::LeftWing) && self.is_gone(Part::RightWing)
    }

    /// A step while the stage's card shows, in which it only comes.
    pub(crate) fn come(&mut self) {
        self.steps = self.steps.saturating_add(1);
        self.move_pieces();
    }

    /// A step of the fight. Answers where a Dart comes from, if one comes.
    pub(crate) fn step(&mut self, sky: &mut Sky<'_>) -> [Option<Place>; 2] {
        self.steps = self.steps.saturating_add(1);
        self.rings.iter_mut().for_each(Ring::turn);
        match self.boss {
            Boss::Lantern => self.light(sky),
            Boss::Loom => self.weave(sky),
            Boss::Orrery => self.circle(sky),
            Boss::Zenith => self.press_on(sky),
        }
        self.move_pieces();
        self.send_darts(sky)
    }

    fn move_pieces(&mut self) {
        for number in 0..self.pieces.len() {
            let place = self.place_of(self.pieces[number].part);
            let piece = &mut self.pieces[number];
            piece.before = piece.place;
            piece.place = place;
        }
    }

    fn place_of(&self, part: Part) -> Place {
        let on_ring = |number: usize| {
            // Halfway between two gaps.
            let ring = &self.rings[number];
            let moon = ring.turned + Turn(ring.share() / 2);
            moon.way(ring.radius * Place::UNIT)
        };
        let from_middle = match part {
            Part::LeftPod => Place::units(-84, 0),
            Part::RightPod => Place::units(84, 0),
            Part::Lamp | Part::Core => Place::default(),
            Part::Shuttle => Place { x: self.shuttle, y: 0 },
            Part::OuterMoon => on_ring(0),
            Part::MiddleMoon => on_ring(1),
            Part::InnerMoon => on_ring(2),
            Part::LeftWing => Place::units(-104, -14),
            Part::RightWing => Place::units(104, -14),
            Part::Crossbar => Place::units(0, 72),
        };
        self.middle() + from_middle
    }

    /// What a bolt meets that goes from `from` to `to`.
    pub(crate) fn met(&self, from: Place, to: Place) -> Option<Met> {
        for (number, piece) in self.pieces.iter().enumerate() {
            if piece.left > 0 && piece.is_hit(from, to) {
                return Some(if self.is_open(piece) { Met::Piece(number) } else { Met::Shut });
            }
        }
        let middle = self.middle();
        let ring = |ring: &Ring| ring.is_hit(from - middle, to - middle);
        self.rings.iter().any(ring).then_some(Met::Shut)
    }

    /// Takes `hits` off the piece of `number`, and answers whether it is
    /// gone with them.
    pub(crate) fn hurt(&mut self, number: usize, hits: u16) -> bool {
        let piece = &mut self.pieces[number];
        piece.left = piece.left.saturating_sub(hits);
        if piece.left > 0 {
            return false;
        }
        piece.gun = Gun::default();
        let part = piece.part;
        let moon = [Part::OuterMoon, Part::MiddleMoon, Part::InnerMoon];
        if let Some(ring) = moon.iter().position(|&moon| moon == part) {
            self.rings[ring].stops = true;
        }
        let sent = u8::from(self.wings_are_gone()) + u8::from(self.is_gone(Part::Crossbar));
        if self.boss == Boss::Zenith && sent > self.waves && !self.is_over() {
            self.waves = sent;
            self.darts = zenith::WAVE;
            self.next_dart = WARNING;
            self.thread = None;
        }
        true
    }

    /// How far the next ring of shots is turned, in degrees: by a third of
    /// the way from one of its shots to the next more than the last.
    fn next_ring(&mut self) -> i32 {
        let turned = 15 * (self.turns % 3);
        self.turns = (self.turns + 1) % RINGS;
        i32::from(turned)
    }

    /// Holds back whatever is about to fire, as after a lost ship.
    pub(crate) fn hold(&mut self) {
        self.pieces.iter_mut().for_each(|piece| piece.gun.hold());
        if let Some(thread) = &mut self.thread {
            thread.gun.hold();
        }
        self.next_dart = self.next_dart.max(2 * WARNING);
    }

    /// Counts the gun of the piece at `number`, which fires every `pause`
    /// steps and for the first time `first` steps after it begins. Answers
    /// whence it fires, if it does.
    fn fires(&mut self, number: usize, first: u32, pause: u32, sky: &Sky<'_>) -> Option<Place> {
        let piece = &mut self.pieces[number];
        if piece.left == 0 || sky.ship.is_none() {
            return None;
        }
        // Pauses are a few seconds, far below a u16 of steps.
        if !piece.gun.is_set() {
            piece.gun = Gun::in_steps(first.max(WARNING.into()) as u16);
        }
        let fires = piece.gun.fires();
        if fires {
            piece.gun = Gun::in_steps(pause.max(WARNING.into()) as u16);
        }
        fires.then_some(piece.place)
    }

    /// The height from which its threads fall: the foot of the frame or of the
    /// crossbar.
    pub(crate) fn threads_from(&self) -> i32 {
        self.middle().y + if self.boss == Boss::Loom { 36 } else { 88 } * Place::UNIT
    }

    /// Lets threads fall, one every `pause` steps.
    fn weave_threads(&mut self, pause: u32, sky: &mut Sky<'_>) {
        let y = self.threads_from();
        if sky.ship.is_none() {
            return;
        }
        let Some(thread) = &mut self.thread else {
            // The first gap is anywhere the second can follow it.
            let gap = GAP + sky.random.below((WIDTH - 2 * GAP) as u32) as i32;
            let steps = pause.max(WARNING.into()) as u16;
            self.thread = Some(Thread { gap, gun: Gun::in_steps(steps) });
            return;
        };
        if !thread.gun.fires() {
            return;
        }
        sky.drop_thread(y, thread.gap);
        // Not farther than the ship goes in half a second, so that the next
        // gap is within reach wherever the row before let it through.
        let least = (thread.gap - FARTHEST_GAP).max(GAP / 2);
        let most = (thread.gap + FARTHEST_GAP).min(WIDTH - GAP / 2);
        thread.gap = least + sky.random.below((most - least) as u32) as i32;
        thread.gun = Gun::in_steps(pause.max(WARNING.into()) as u16);
    }

    /// Sends the next Dart that comes with it, or a pair of them.
    fn send_darts(&mut self, sky: &Sky<'_>) -> [Option<Place>; 2] {
        if self.darts == 0 || sky.ship.is_none() {
            return [None; 2];
        }
        self.next_dart = self.next_dart.saturating_sub(1);
        if self.next_dart > 0 {
            return [None; 2];
        }
        let above = |x: i32| Some(Place::units(x, -20));
        if self.boss == Boss::Loom {
            self.darts = 0;
            return [above(50), above(430)];
        }
        self.darts -= 1;
        self.next_dart = sky.press.between_attacks(7) as u16;
        [above(if self.darts.is_multiple_of(2) { 90 } else { 390 }), None]
    }

    /// Whether a kept fight is one there can be.
    pub(crate) fn sound(&self, press: Press) -> bool {
        let whole = Fight::new(self.boss, press);
        let bound = |place: Place| place.is_near();
        self.pieces.len() == whole.pieces.len()
            && self.pieces.iter().zip(&whole.pieces).all(|(piece, new)| {
                (piece.part, piece.of) == (new.part, new.of)
                    && piece.left <= piece.of
                    && bound(piece.place)
                    && bound(piece.before)
            })
            && !self.is_over()
            && self.rings.len() == whole.rings.len()
            && self.rings.iter().zip(&whole.rings).all(|(ring, new)| {
                (ring.radius, ring.gaps, ring.gap) == (new.radius, new.gaps, new.gap)
            })
            && self.thread.is_none_or(|thread| (0..=WIDTH).contains(&thread.gap))
            && (-MIDDLE..=MIDDLE).contains(&self.shuttle)
            && self.darts <= zenith::WAVE
            && self.turns < RINGS
    }
}

/// The attacks after which rings and threes come round: they take turns, and
/// each third ring is turned like the first.
const RINGS: u8 = 6;
/// How far the gap of a thread is from that of the one before, at most.
const FARTHEST_GAP: i32 = 180 * Place::UNIT;

impl Piece {
    /// Whether a bolt that goes from `from` to `to` hits it.
    fn is_hit(&self, from: Place, to: Place) -> bool {
        // A bolt is 4 units wide.
        match self.part.shape() {
            Shape::Round(radius) => {
                meet((from, to), (self.before, self.place), (radius + 2) * Place::UNIT)
            }
            // A bolt and a bar together make no more than 8 units in a step,
            // less than half of any bar's height, so where the bolt is after
            // each step tells.
            Shape::Bar(across, up) => {
                let way = to - self.place;
                way.x.abs() <= (across + 2) * Place::UNIT && way.y.abs() <= up * Place::UNIT
            }
        }
    }
}
