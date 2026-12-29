// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What meets in a step: bolts and drones, shots and the ship's core, the
//! ship and what falls. Everything is swept over the whole step.

use super::boss::Met;
use super::drone::{Drone, Kind, REACH, split_way};
use super::place::{Place, meet};
use super::ship::{CORE, Ship};
use super::shot::{Bolt, Capsule, Near, is_in_field};
use super::zap;
use super::{Boss, Event, Game, HEIGHT, Input, Power, STEPS, Turn};

/// How far a bolt goes in a step: 720 units a second.
pub(super) const BOLT: i32 = 720 * Place::UNIT / STEPS as i32;
/// How far above the ship's middle its bolts leave.
const NOSE: Place = Place::units(0, -24);
/// How far a Twin's bolts are to each side.
const TWIN: i32 = 10 * Place::UNIT;
/// How far a Fan's bolts are turned, in degrees.
const FAN: i32 = 12;
/// The volleys in the air at once and the steps from one to the next, and
/// the same with Rapid.
const VOLLEYS: (usize, u8) = (2, 36);
const RAPID: (usize, u8) = (4, 22);
/// The most bolts in the air: four volleys of three.
pub(super) const MOST_BOLTS: usize = RAPID.0 * 3;
/// How far to each side of the ship something is ahead of it, for help that
/// fires by itself.
const AHEAD: i32 = 40 * Place::UNIT;

/// How near a shot's middle to that of the core hits it.
const HIT: i32 = CORE + 2 * Place::UNIT;
/// How near it is a near miss: 14 units from the core.
const NEAR: i32 = CORE + 14 * Place::UNIT;
/// How near a drone's middle to that of the core touches it.
const TOUCH: i32 = CORE + 9 * Place::UNIT;

/// The most capsules that fall at once, and how far one falls in a step: 120
/// units a second.
pub(super) const MOST_CAPSULES: usize = 2;
const FALLS: i32 = 120 * Place::UNIT / STEPS as i32;
/// How near a capsule is caught by the ship, which is as large as its shape.
const CATCH: i32 = 30 * Place::UNIT;
/// The points for a capsule and for a part of a boss.
const CAPSULE: u32 = 50;
const PART: u32 = 500;
/// The stage from which a Seed splits.
const SEEDS_SPLIT: u8 = 11;

impl Game {
    /// Fires a volley when the ship may.
    pub(super) fn fire(&mut self, input: Input, events: &mut Vec<Event>) {
        self.ship.reloads = self.ship.reloads.saturating_sub(1);
        let wants = input.fire || (self.help.fire_by_itself && self.is_something_ahead());
        let (most, reloads) = if self.powers.rapid > 0 { RAPID } else { VOLLEYS };
        if !wants || self.ship.reloads > 0 || !self.ship.is_there() || self.in_the_air() >= most {
            return;
        }
        self.ship.reloads = reloads;
        self.volleys = self.volleys.saturating_add(1);
        let nose = self.ship.place + NOSE;
        let up = Place { x: 0, y: -BOLT };
        let mut bolt = |aside: i32, turn: i32| {
            let place = nose + Place { x: aside, y: 0 };
            let by = up.turned(Turn::degrees(turn));
            self.bolts.push(Bolt { before: place, place, by, volley: self.volleys, hit: false });
        };
        let bolts = if self.powers.twin > 0 {
            bolt(-TWIN, 0);
            bolt(TWIN, 0);
            2
        } else if self.powers.fan > 0 {
            bolt(0, 0);
            bolt(0, FAN);
            bolt(0, -FAN);
            3
        } else {
            bolt(0, 0);
            1
        };
        events.push(Event::Volley { bolts });
    }

    /// The volleys in the air. Those of one follow each other.
    fn in_the_air(&self) -> usize {
        let other = |pair: &[Bolt]| pair[0].volley != pair[1].volley;
        let more = self.bolts.windows(2).filter(|pair| other(pair)).count();
        more + usize::from(!self.bolts.is_empty())
    }

    fn is_something_ahead(&self) -> bool {
        let ship = self.ship.place;
        let ahead = |place: Place| (place.x - ship.x).abs() < AHEAD && place.y < ship.y;
        let drone = |drone: &Drone| drone.is_there() && ahead(drone.place);
        self.drones.iter().any(drone)
            || self.fight.as_ref().is_some_and(|fight| {
                fight.pieces.iter().any(|piece| fight.is_open(piece) && ahead(piece.place))
            })
    }

    /// Moves the ship's bolts, each until it meets something.
    pub(super) fn bolts_go(&mut self, events: &mut Vec<Event>) {
        let mut number = 0;
        while number < self.bolts.len() {
            let bolt = &mut self.bolts[number];
            bolt.before = bolt.place;
            bolt.place = bolt.place + bolt.by;
            let (from, to, volley) = (bolt.before, bolt.place, bolt.volley);
            if self.bolt_meets(from, to, volley, events) || !is_in_field(to) {
                self.bolts.remove(number);
            } else {
                number += 1;
            }
        }
    }

    /// Whether a bolt met something on its way from `from` to `to`.
    fn bolt_meets(&mut self, from: Place, to: Place, volley: u32, events: &mut Vec<Event>) -> bool {
        let hit = (0..self.drones.len())
            .filter(|&number| {
                let drone = &self.drones[number];
                drone.is_there() && meet((from, to), (drone.before, drone.place), REACH)
            })
            // The lowest is the one a bolt comes to first.
            .max_by_key(|&number| self.drones[number].place.y);
        if let Some(number) = hit {
            self.count_hit(volley);
            let drone = &mut self.drones[number];
            drone.hits -= 1;
            if drone.hits > 0 {
                events.push(Event::Cracked { place: drone.place });
            } else {
                self.take_down(number, None, events);
            }
            return true;
        }
        match self.fight.as_ref().and_then(|fight| fight.met(from, to)) {
            Some(Met::Piece(number)) => {
                self.count_hit(volley);
                self.hurt(number, 1, to, events);
                true
            }
            Some(Met::Shut) => {
                events.push(Event::Rang { place: to });
                true
            }
            None => false,
        }
    }

    /// Counts a volley as one that hit, once.
    fn count_hit(&mut self, volley: u32) {
        let of_volley = |bolt: &&mut Bolt| bolt.volley == volley;
        let mut first = true;
        for bolt in self.bolts.iter_mut().filter(of_volley) {
            first &= !bolt.hit;
            bolt.hit = true;
        }
        self.volleys_hit += u32::from(first);
    }

    /// Takes the drone of `number` out of the sky. The Zap gives the points
    /// that it brings.
    pub(super) fn take_down(
        &mut self,
        number: usize,
        zapped: Option<u32>,
        events: &mut Vec<Event>,
    ) {
        let drone = self.drones.remove(number);
        let (kind, place) = (drone.kind, drone.place);
        let points = zapped.unwrap_or(kind.worth(drone.is_diving()));
        let splits = kind == Kind::Seed && zapped.is_none() && self.stage.number >= SEEDS_SPLIT;
        let star = drone.seat;
        events.push(Event::Down { kind, place, points, star, zapped: zapped.is_some(), splits });
        if splits {
            for left in [true, false] {
                let way = split_way(place, self.ship.place, left);
                self.drones.push(Drone::loose(place, way, false));
            }
        }
        self.earn(points, events);
        if drone.is_diving() && zapped.is_none() {
            self.fill(2, events);
        }
        let one_in = if kind == Kind::Prism { 3 } else { 8 };
        if (kind == Kind::Prism || drone.is_diving()) && self.random.below(one_in) == 0 {
            self.drop_capsule(place, events);
        }
    }

    /// Takes `hits` off the boss's piece of `number`, which was met at `at`.
    pub(super) fn hurt(&mut self, number: usize, hits: u16, at: Place, events: &mut Vec<Event>) {
        let Some(fight) = &mut self.fight else { return };
        let (boss, part, place) =
            (fight.boss, fight.pieces[number].part, fight.pieces[number].place);
        let half = fight.pieces[number].of / 2;
        let was_strong = fight.pieces[number].left > half;
        if !fight.hurt(number, hits) {
            events.push(Event::Struck { part, place: at });
            if boss == Boss::Loom && was_strong && fight.pieces[number].left <= half {
                self.drop_capsule(place, events);
            }
            return;
        }
        if !fight.is_over() {
            events.push(Event::PartDown { part, place, points: PART });
            self.drop_capsule(place, events);
            self.earn(PART, events);
            return;
        }
        events.push(Event::Beaten { boss, place, points: boss.worth() });
        self.fight = None;
        self.drones.clear();
        self.shots.clear();
        self.earn(boss.worth(), events);
    }

    /// Lets a capsule fall, unless as many fall as may.
    fn drop_capsule(&mut self, place: Place, events: &mut Vec<Event>) {
        if self.capsules.len() >= MOST_CAPSULES {
            return;
        }
        // A drone on its way in may be half outside, where no ship comes.
        let place = Place { x: place.x.clamp(Ship::FROM.x, Ship::TO.x), ..place };
        let room = self.ships < self.most_ships();
        let power = Power::by_chance(&mut self.random, room);
        self.capsules.push(Capsule { power, before: place, place });
        events.push(Event::Dropped { power, place });
    }

    /// Moves the drones' shots, and finds what they meet.
    pub(super) fn shots_go(&mut self, events: &mut Vec<Event>) {
        let ship = (self.ship.before, self.ship.place);
        let there = self.ship.is_there() && self.ship.cover == 0;
        let mut halves = 0;
        let mut hit = false;
        for shot in &mut self.shots {
            shot.go();
            if !there {
                continue;
            }
            let way = (shot.before, shot.place);
            if meet(way, ship, HIT) {
                hit |= !self.help.nothing_hits;
                shot.near = Near::Counted;
            } else if shot.near == Near::Never && meet(way, ship, NEAR) {
                shot.near = Near::Here;
            }
            if shot.near == Near::Here && !meet((shot.place, shot.place), (ship.1, ship.1), NEAR) {
                shot.near = Near::Counted;
                halves += 1;
                events.push(Event::Near { place: ship.1 });
            }
        }
        self.shots.retain(|shot| shot.is_in_field());
        self.fill(halves, events);
        if hit {
            self.hit_ship(events);
            // A shield takes with it what is near.
            self.shots.retain(|shot| !meet((shot.place, shot.place), (ship.1, ship.1), NEAR));
        }
    }

    /// Finds the drones that dive into the ship.
    pub(super) fn meet_drones(&mut self, events: &mut Vec<Event>) {
        if !self.ship.is_there() || self.ship.cover > 0 || self.help.nothing_hits {
            return;
        }
        let ship = (self.ship.before, self.ship.place);
        let touches =
            |drone: &Drone| drone.is_there() && meet((drone.before, drone.place), ship, TOUCH);
        if self.drones.iter().any(touches) {
            self.hit_ship(events);
        }
    }

    /// Moves the capsules, and finds those that the ship catches.
    pub(super) fn capsules_fall(&mut self, events: &mut Vec<Event>) {
        let ship = (self.ship.before, self.ship.place);
        let there = self.ship.is_there();
        let mut caught = Vec::new();
        self.capsules.retain_mut(|capsule| {
            capsule.before = capsule.place;
            capsule.place.y += FALLS;
            let catches = there && meet((capsule.before, capsule.place), ship, CATCH);
            if catches {
                caught.push(*capsule);
            }
            !catches && capsule.place.y < HEIGHT + 2 * CATCH
        });
        for Capsule { power, place, .. } in caught {
            events.push(Event::Caught { power, place, points: CAPSULE });
            self.powers.take(power);
            if power == Power::Life {
                self.win_ship(events);
            }
            self.earn(CAPSULE, events);
        }
    }

    /// Fills the Zap's meter by so many halves of its parts.
    fn fill(&mut self, halves: u8, events: &mut Vec<Event>) {
        let before = self.meter;
        self.meter = (self.meter + halves).min(zap::FULL);
        if before < zap::FULL && self.meter == zap::FULL {
            events.push(Event::ZapReady);
        }
    }
}
