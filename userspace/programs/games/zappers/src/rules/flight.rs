// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the drones do in a step: they come by their waves' ways, hang in the
//! figure as it moves, dive by turns and fire, and come home over the top of
//! the field.

use super::drone::{Drone, Flight, NEXT_SHOT, STANDS, boss_dart_way};
use super::figure::OUT;
use super::place::Place;
use super::shot::{Gun, WARNING};
use super::sky::Sky;
use super::way::Way;
use super::{Event, First, Game, HEIGHT, Kind, MIDDLE, Seat};
use crate::stages::Stage;

/// How far a drone goes in a second on its way to its seat at Normal, in
/// units.
const COMES: i32 = 420;
/// The steps between drones that dive one after the other.
const FOLLOWS: u16 = 40;
/// A later wave comes when no more than this many drones of those before it
/// are left.
const FEW: usize = 4;

impl Game {
    /// Moves the drones and the boss, and lets them fire.
    pub(super) fn fly(&mut self, events: &mut Vec<Event>) {
        self.call_waves();
        self.start_dives(events);
        let ship = self.ship.is_there().then_some(self.ship.place);
        let mut sky = Sky {
            press: self.press(),
            ship,
            random: &mut self.random,
            shots: &mut self.shots,
            events,
        };
        if let Some(fight) = &mut self.fight {
            for from in fight.step(&mut sky).into_iter().flatten() {
                let way = boss_dart_way(from, self.ship.place);
                self.drones.push(Drone::loose(from, way, true));
            }
        }
        for drone in &mut self.drones {
            drone.before = drone.place;
            drone.fly(&self.stage, self.groups.0, self.hung, &mut sky);
        }
        // One without a seat leaves for good at the foot of the field.
        self.drones.retain(|drone| drone.seat.is_some() || drone.is_diving());
    }

    /// Calls the next group of waves once few of those before are left.
    fn call_waves(&mut self) {
        if self.groups.0 == self.groups.1 {
            return;
        }
        let called = self.groups.0;
        let waits =
            |drone: &&Drone| matches!(drone.flight, Flight::Waits { group, .. } if group > called);
        if self.drones.len() - self.drones.iter().filter(waits).count() <= FEW {
            self.groups.0 += 1;
        }
    }

    /// Sends the next drones down when it is time. None dives while more of
    /// those that were called are out of sight than hang in the figure, nor
    /// while the ship is away or under its cover.
    fn start_dives(&mut self, events: &mut Vec<Event>) {
        self.leave(events);
        let called = self.groups.0;
        let waits =
            |drone: &&Drone| matches!(drone.flight, Flight::Waits { group, .. } if group <= called);
        let hangs = |drone: &&Drone| matches!(drone.flight, Flight::InPlace { .. });
        let coming = self.drones.iter().filter(waits).count();
        let hanging = self.drones.iter().filter(hangs).count();
        if !self.ship.is_there() || self.ship.cover > 0 || coming > hanging {
            return;
        }
        self.next_dive = self.next_dive.saturating_sub(1);
        // A turn that comes while none hangs there waits for the first.
        if self.next_dive > 0 || hanging == 0 {
            return;
        }
        let there = self.drones.iter().filter(|drone| drone.seat.is_some()).count();
        self.next_dive = self.press().between_dives(there, self.stage.seats.len());
        let leaving = self.drones.iter().filter(|drone| drone.is_leaving()).count();
        let room = (self.press().divers() as usize).saturating_sub(leaving);
        let together = usize::from(self.stage.dives.together).min(room);
        for (after, number) in (0..).zip(self.who_dives(together)) {
            let leaves = Some(after * FOLLOWS + 1);
            self.drones[number].flight = Flight::InPlace { leaves };
        }
    }

    /// Lets those dive whose time has come.
    fn leave(&mut self, events: &mut Vec<Event>) {
        for drone in &mut self.drones {
            let Flight::InPlace { leaves: Some(left) } = &mut drone.flight else { continue };
            *left -= 1;
            if *left == 0 {
                drone.dive(self.ship.place, &mut self.random);
                self.dives = self.dives.wrapping_add(1);
                events.push(Event::Dives { kind: drone.kind, place: drone.place });
            }
        }
    }

    /// The next `count` drones to dive, by the stage's order.
    fn who_dives(&mut self, count: usize) -> Vec<usize> {
        let mut ready: Vec<usize> = (0..self.drones.len())
            .filter(|&number| self.drones[number].flight == Flight::InPlace { leaves: None })
            .collect();
        let place = |number: usize| self.drones[number].place;
        let seat = |number: usize| -> Option<&Seat> {
            self.stage.seats.get(usize::from(self.drones[number].seat?))
        };
        match self.stage.dives.first {
            First::Any => self.random.shuffle(&mut ready),
            First::Lowest => ready.sort_by_key(|&number| -place(number).y),
            First::Nearest => {
                let ship = self.ship.place.x;
                ready.sort_by_key(|&number| (place(number).x - ship).abs());
            }
            First::Sides => {
                // The outermost of each half, one half after the other.
                ready.sort_by_key(|&number| place(number).x);
                let left = ready.iter().filter(|&&number| place(number).x < MIDDLE).count();
                let mut right = ready.split_off(left);
                right.reverse();
                if self.dives % 2 == 1 {
                    std::mem::swap(&mut ready, &mut right);
                }
                let longest = ready.len().max(right.len());
                let turns = |at: usize| [ready.get(at).copied(), right.get(at).copied()];
                ready = (0..longest).flat_map(turns).flatten().collect();
            }
            First::Stars => ready.sort_by_key(|&number| seat(number).map(|seat| seat.line)),
            // They are kept in the order they came.
            First::Leaders => {}
            First::Line => {
                let mut lines: Vec<u8> =
                    ready.iter().filter_map(|&number| seat(number)?.line).collect();
                lines.dedup();
                let line = self.random.pick(&lines).copied();
                ready.sort_by_key(|&number| seat(number).and_then(|seat| seat.line) != line);
            }
        }
        ready.truncate(count);
        ready
    }
}

impl Drone {
    /// A step of its flight. `called` is the last group of waves that may
    /// come, and `hung` how long the figure has moved.
    fn fly(&mut self, stage: &Stage, called: u8, hung: u32, sky: &mut Sky<'_>) {
        let pace = self.pace(sky.press);
        let seat = self.seat.map(|seat| &stage.seats[usize::from(seat)]);
        match &mut self.flight {
            Flight::Waits { group, steps } => {
                if *group > called {
                    return;
                }
                if *steps > 1 {
                    *steps -= 1;
                    return;
                }
                let Some(way) = first_way(stage, self.seat) else { return };
                self.place = way.place();
                self.before = self.place;
                self.flight = Flight::Comes(way);
            }
            Flight::Comes(way) => {
                way.go(sky.press.pace(COMES));
                let Some(seat) = seat else { return };
                let now = stage.moves.place(seat.place, hung);
                if way.is_over() {
                    self.place = now;
                    self.flight = Flight::InPlace { leaves: None };
                } else {
                    // The figure has moved on since the way was laid, and the
                    // drone makes up for it on the last stretch.
                    let part = if way.is_last() { way.behind().1 } else { 0 };
                    self.place = way.place() + (now - seat.place).part(part);
                }
            }
            Flight::InPlace { .. } => {
                if let Some(seat) = seat {
                    self.place = stage.moves.place(seat.place, hung);
                }
            }
            Flight::Dives { way, stood } => {
                if self.kind == Kind::Prism && way.behind().0 == 1 && *stood < STANDS {
                    // It fires while it stands, and brightens for that.
                    if *stood == 0 {
                        self.gun = Gun::in_steps(WARNING);
                    }
                    *stood += 1;
                } else {
                    way.go(pace);
                    self.place = way.place();
                    if way.is_over() || self.place.y > HEIGHT + OUT {
                        self.come_round(stage);
                    }
                }
                self.fire(sky);
            }
        }
    }

    /// Fires in a dive when it is time.
    fn fire(&mut self, sky: &mut Sky<'_>) {
        if !self.gun.fires() {
            return;
        }
        self.shots = self.shots.saturating_sub(1);
        if self.shots > 0 {
            self.gun = Gun::in_steps(NEXT_SHOT);
        }
        let fan: &[i32] = if self.kind == Kind::Prism { &[-14, 0, 14] } else { &[0] };
        sky.fire_at_ship(self.place, fan);
    }

    /// Leaves the foot of the field and comes home over its top. One without
    /// a seat is over its way then, and gone.
    fn come_round(&mut self, stage: &Stage) {
        let Some(seat) = self.seat.map(|seat| &stage.seats[usize::from(seat)]) else {
            self.flight = Flight::Waits { group: 0, steps: 1 };
            return;
        };
        let above = Place { x: (seat.place.x + self.place.x) / 2, y: -OUT };
        self.place = above;
        self.before = above;
        self.gun = Gun::default();
        let down = Place { x: 0, y: seat.place.y - above.y };
        self.flight = Flight::Comes(Way::through(down, &[above, seat.place]));
    }

    /// Goes back to its seat from wherever it dives, as after a lost ship.
    /// One that has none dives on.
    pub(super) fn go_home(&mut self, stage: &Stage) {
        self.gun = Gun::default();
        if let Flight::InPlace { leaves } = &mut self.flight {
            *leaves = None;
        }
        let Some(seat) = self.seat.filter(|_| self.is_diving()) else { return };
        let seat = stage.seats[usize::from(seat)].place;
        let ahead = Place { x: 0, y: (self.place.y - self.before.y).signum() * 60 * Place::UNIT };
        self.flight = Flight::Comes(Way::through(ahead, &[self.place, seat]));
    }

    /// Whether a kept drone is one there can be, with `groups` the last group
    /// of waves of the stage.
    pub(super) fn sound(&self, groups: u8) -> bool {
        (1..=self.kind.hits()).contains(&self.hits)
            && self.place.is_near()
            && self.before.is_near()
            && match &self.flight {
                Flight::Waits { group, steps } => {
                    self.seat.is_some() && *group <= groups && *steps > 0
                }
                Flight::Comes(way) => self.seat.is_some() && way.sound(),
                Flight::InPlace { leaves } => {
                    self.seat.is_some() && leaves.is_none_or(|left| left > 0)
                }
                Flight::Dives { way, .. } => way.sound(),
            }
    }
}

/// The way by which the drone of `seat` comes with its wave. The reader of
/// the stages makes sure that every seat is in one.
fn first_way(stage: &Stage, seat: Option<u8>) -> Option<Way> {
    let to = stage.seats.get(usize::from(seat?))?.place;
    stage.waves.iter().find_map(|wave| {
        let number = wave.seats.iter().position(|&other| Some(other) == seat)?;
        Some(wave.way(number, to))
    })
}
