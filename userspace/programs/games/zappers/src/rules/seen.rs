// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Seen`]: all a person may see of a game now. The painter, the words for a
//! screen reader and an AI client get this and nothing else.
//!
//! What moves is a [`Moving`], with its place before the last step and after
//! it, between which a frame draws it. Brightness runs from 0 to 255, evenly
//! over the half second before something fires.

use super::boss::{Fight, Piece, Ring};
use super::drone::{Drone, Flight};
use super::place::Turn;
use super::ship::COVER;
use super::shot::Capsule;
use super::sky::GAP;
use super::{Boss, Ending, Game, Kind, OPENING, Part, Place, Power, Status, zap};

/// How far into a dive or a way home a drone is turned all the way in which
/// it flies.
const TURNS_WITHIN: i32 = 60 * Place::UNIT;

/// Where something was before the last step, and where it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moving {
    /// Before the last step.
    pub before: Place,
    /// After it.
    pub place: Place,
}

/// The ship as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenShip {
    /// Where.
    pub at: Moving,
    /// How much of its cover is left, from 255 to 0.
    pub cover: u8,
    /// Whether it has a shield.
    pub shield: bool,
}

/// A place of the figure: one of its stars, or a point on a line of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Star {
    /// Where it hangs.
    pub place: Place,
    /// Whether it is a star of the figure and not a point on a line.
    pub is_star: bool,
    /// Whether its drone is gone, so that it shines.
    pub lit: bool,
}

/// A drone as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenDrone {
    /// Which kind.
    pub kind: Kind,
    /// Its place in the figure, by its number in [`Seen::stars`]; none for a
    /// Dart that came off a Seed or with a boss.
    pub star: Option<u8>,
    /// Where.
    pub at: Moving,
    /// How far it is turned the way it flies, from one place to the other:
    /// 0 in the figure, where its point is down, and 255 in full flight. A
    /// Prism never turns.
    pub turned: u8,
    /// Whether it dives.
    pub dives: bool,
    /// How bright it is before it fires.
    pub bright: u8,
    /// Whether it has taken a hit.
    pub cracked: bool,
}

/// A part of a boss as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenPart {
    /// Which.
    pub part: Part,
    /// Where.
    pub at: Moving,
    /// The hits it still takes; 0 for one that is gone.
    pub left: u16,
    /// The hits it took at first.
    pub of: u16,
    /// Whether it can be hit now.
    pub open: bool,
    /// How bright it is before it fires.
    pub bright: u8,
}

/// A ring that turns round a boss's core and stops bolts but at its gaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenRing {
    /// Its radius in units.
    pub radius: i32,
    /// The width of each gap, in degrees.
    pub gap: u8,
    /// How far the middle of each gap is turned from straight down.
    pub gaps: Vec<Turn>,
    /// How far the ring turned in the last step.
    pub by: Turn,
}

/// The gap of a thread that is about to fall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenGap {
    /// The middle of it, at the height from which the thread falls.
    pub place: Place,
    /// Its width, in a place's numbers.
    pub width: i32,
    /// How bright the mark is.
    pub bright: u8,
}

/// A boss as it is seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenBoss {
    /// Which.
    pub boss: Boss,
    /// The middle of it.
    pub at: Moving,
    /// All its parts, those that are gone too.
    pub parts: Vec<SeenPart>,
    /// The rings round its core.
    pub rings: Vec<SeenRing>,
    /// The gap of the next thread, once it is marked.
    pub gap: Option<SeenGap>,
}

/// A power that runs out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenPower {
    /// Which.
    pub power: Power,
    /// The steps left, of `of`.
    pub left: u16,
    /// The steps it lasts.
    pub of: u16,
}

/// What a cleared stage brings beside its drones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brought {
    /// How many of a hundred volleys hit.
    pub accuracy: u8,
    /// The points for that.
    pub points: u32,
    /// The points for no ship lost, which puts the figure in the sky in gold;
    /// 0 when one was.
    pub none_lost: u32,
}

/// What a person may see of a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Where the game stands.
    pub status: Status,
    /// The number of the stage.
    pub stage: u8,
    /// Its name.
    pub name: &'static str,
    /// From 1; from the second on, the stages of Endless.
    pub round: u32,
    /// Whether the stage's card shows, before anything comes.
    pub opening: bool,
    /// The places of the figure: its stars, then the points on its lines.
    pub stars: Vec<Star>,
    /// The lines from star to star, by their numbers in `stars`.
    pub lines: &'static [(u8, u8)],
    /// The ship, unless it is lost and the next is not there yet.
    pub ship: Option<SeenShip>,
    /// The ships there are, the one that flies among them.
    pub ships: u8,
    /// The drones in the field.
    pub drones: Vec<SeenDrone>,
    /// The boss.
    pub boss: Option<SeenBoss>,
    /// The ship's bolts.
    pub bolts: Vec<Moving>,
    /// The shots of drones and bosses.
    pub shots: Vec<Moving>,
    /// The capsules that fall.
    pub capsules: Vec<(Power, Moving)>,
    /// How full the Zap's meter is, of `zap_full`.
    pub zap: u8,
    /// The halves of the meter's 12 parts.
    pub zap_full: u8,
    /// The powers that run out; the shield is the ship's.
    pub powers: Vec<SeenPower>,
    /// The points.
    pub score: u32,
    /// What the stage brought, once it is cleared.
    pub brought: Option<Brought>,
    /// The time the steps took, in milliseconds.
    pub played_ms: u64,
    /// Whether the game was ever played with help.
    pub helped: bool,
}

impl Game {
    /// What a person may see now.
    #[must_use]
    pub fn seen(&self) -> Seen {
        let ship = SeenShip {
            at: Moving { before: self.ship.before, place: self.ship.place },
            cover: (u32::from(self.ship.cover) * 255 / u32::from(COVER)) as u8,
            shield: self.powers.shield,
        };
        let powers = self
            .powers
            .timed()
            .filter_map(|(power, left)| Some(SeenPower { power, left, of: power.steps()? }));
        let bolts = self.bolts.iter();
        let shots = self.shots.iter();
        let capsules = self.capsules.iter();
        let stage = self.stage.whole();
        Seen {
            status: self.status,
            stage: self.stage.number,
            name: &stage.name,
            round: self.round,
            opening: self.status == Status::Playing && self.steps <= OPENING,
            stars: self.seen_stars(),
            lines: &stage.lines,
            ship: self.ship.is_there().then_some(ship),
            ships: self.ships,
            drones: self.drones.iter().filter(|drone| drone.is_there()).map(Drone::seen).collect(),
            boss: self.fight.as_ref().map(Fight::seen),
            bolts: bolts.map(|bolt| Moving { before: bolt.before, place: bolt.place }).collect(),
            shots: shots.map(|shot| Moving { before: shot.before, place: shot.place }).collect(),
            capsules: capsules
                .map(|&Capsule { power, before, place }| (power, Moving { before, place }))
                .collect(),
            zap: self.meter,
            zap_full: zap::FULL,
            powers: powers.collect(),
            score: self.score,
            brought: matches!(self.status, Status::Cleared | Status::Over(Ending::Cleared))
                .then(|| self.brought()),
            played_ms: self.played / 1000,
            helped: self.helped,
        }
    }

    fn seen_stars(&self) -> Vec<Star> {
        let mut taken = vec![false; self.stage.seats.len()];
        for seat in self.drones.iter().filter_map(|drone| drone.seat) {
            taken[usize::from(seat)] = true;
        }
        // The stars of a boss's figure have no seats; they shine once it is
        // beaten.
        let beaten = self.stage.boss.is_some() && self.fight.is_none();
        let stars = self.stage.stars.len();
        let on_lines = self.stage.seats.iter().skip(stars).map(|seat| &seat.place);
        let star = |(number, &place): (usize, &Place)| Star {
            place: self.stage.moves.place(place, self.hung),
            is_star: number < stars,
            lit: taken.get(number).map_or(beaten, |taken| !taken),
        };
        self.stage.stars.iter().chain(on_lines).enumerate().map(star).collect()
    }
}

impl Drone {
    fn seen(&self) -> SeenDrone {
        let far = match &self.flight {
            // It is the same all round.
            _ if self.kind == Kind::Prism => 0,
            Flight::Waits { .. } | Flight::InPlace { .. } => 0,
            Flight::Comes(way) => way.to_end(),
            Flight::Dives { way, .. } => way.to_start(),
        };
        SeenDrone {
            kind: self.kind,
            star: self.seat,
            at: Moving { before: self.before, place: self.place },
            turned: (far.min(TURNS_WITHIN) * 255 / TURNS_WITHIN) as u8,
            dives: self.is_diving(),
            bright: self.gun.bright(),
            cracked: self.hits < self.kind.hits(),
        }
    }
}

impl Fight {
    fn seen(&self) -> SeenBoss {
        let part = |piece: &Piece| SeenPart {
            part: piece.part,
            at: Moving { before: piece.before, place: piece.place },
            left: piece.left,
            of: piece.of,
            open: self.is_open(piece),
            bright: piece.gun.bright(),
        };
        let gap = self.thread.map(|thread| SeenGap {
            place: Place { x: thread.gap, y: self.threads_from() },
            width: GAP,
            bright: thread.gun.bright(),
        });
        SeenBoss {
            boss: self.boss,
            at: Moving {
                before: self.middle_at(self.steps.saturating_sub(1)),
                place: self.middle(),
            },
            parts: self.pieces.iter().map(part).collect(),
            rings: self.rings.iter().map(Ring::seen).collect(),
            gap: gap.filter(|gap| gap.bright > 0),
        }
    }
}

impl Ring {
    fn seen(&self) -> SeenRing {
        SeenRing {
            radius: self.radius,
            gap: self.gap,
            gaps: self.middles(self.turned).collect(),
            by: if self.stands { Turn::default() } else { self.by },
        }
    }
}
