// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The field of Zenith Zappers: the ship, its shots, the drones, the
//! enemy's shots and the capsules, moved in whole numbers, and the hit
//! tests between them.
//!
//! A position is in 256ths of a unit and the rules run [`STEPS_PER_SECOND`]
//! steps a second, so a seed replays the same game on every machine and at
//! every screen rate. Each moving thing keeps its place before the last
//! step in a [`Place`], so the drawing can blend between the two.
//!
//! Nothing moves more than [`MOST_STEP`] in a step, less than the smallest
//! shot and drone together, so testing for overlap after each step catches
//! every hit: the tests at the bottom of this file hold every speed to that.
//! A near miss is a miss: boxes that only touch do not overlap, the ship is
//! hit on its 10 by 10 core alone, an enemy shot by its middle alone, and a
//! drone across nearly its whole shape. When a hit seems wrong, start with
//! [`overlap`] and the sizes beside it.

use game_kit::angles::{self, cosine, sine};

use crate::flight::{Dive, Walk};

/// Position units in one field unit.
pub const UNIT: i32 = 256;
/// How many steps of the rules run in a second.
pub const STEPS_PER_SECOND: u32 = 240;
/// The field's width in units.
pub const FIELD_WIDTH: i32 = 420;
/// The field's height in units.
pub const FIELD_HEIGHT: i32 = 560;
/// The ship's width in units.
pub const SHIP_WIDTH: i32 = 28;
/// The ship's height in units.
pub const SHIP_HEIGHT: i32 = 24;
/// The middle of the ship, in units from the field's top. The ship's top
/// edge is at 516 and its foot at 540, as the mockup page draws it.
pub const SHIP_Y: i32 = 528;
/// The width and height of the ship's core, in units.
pub const CORE_SIZE: i32 = 10;
/// The farthest anything moves in a step, in 256ths of a unit.
pub const MOST_STEP: i32 = 5 * UNIT;
/// How fast a capsule falls, in units a second.
pub const CAPSULE_SPEED: i32 = 120;
/// How fast the ship's shots rise, in units a second.
pub const BOLT_SPEED: i32 = 840;
/// The angle of a Fan's side shots from straight up, in degrees.
pub const FAN_ANGLE: i32 = 12;
/// The most an enemy shot's course may lean from straight down, in degrees.
pub const MOST_LEAN: i32 = 25;
/// How far outside the field a shot may go before it is dropped, in units.
const MARGIN: i32 = 12;

/// The 256ths of a unit a speed in units a second moves in a step.
pub const fn per_step(units_a_second: i32) -> i32 {
    units_a_second * UNIT / STEPS_PER_SECOND as i32
}

/// Half the width and height of a box, in 256ths of a unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Half {
    /// Half the width.
    pub w: i32,
    /// Half the height.
    pub h: i32,
}

impl Half {
    /// The half sizes of a box `width` by `height` units.
    pub const fn of(width: i32, height: i32) -> Half {
        Half { w: width * UNIT / 2, h: height * UNIT / 2 }
    }
}

/// The ship's shape, which a capsule must touch to be caught.
pub const SHIP_SHAPE: Half = Half::of(SHIP_WIDTH, SHIP_HEIGHT);
/// The ship's core, the only part an enemy hits.
pub const CORE: Half = Half::of(CORE_SIZE, CORE_SIZE);
/// A bolt of the ship, hit by its whole length.
pub const BOLT: Half = Half::of(3, 12);
/// An enemy shot as it is drawn, a small diamond.
pub const SHOT_SHAPE: Half = Half::of(8, 12);
/// The middle of an enemy shot, the only part that hits.
pub const SHOT_MIDDLE: Half = Half::of(4, 4);
/// A capsule.
pub const CAPSULE: Half = Half::of(30, 19);

/// The sine of `sixteenths` of a degree, scaled by [`angles::ONE`].
pub fn sine16(sixteenths: i32) -> i64 {
    let whole = sixteenths.div_euclid(16);
    let part = i64::from(sixteenths.rem_euclid(16));
    (sine(whole) * (16 - part) + sine(whole + 1) * part) / 16
}

/// The cosine of `sixteenths` of a degree, scaled by [`angles::ONE`].
pub fn cosine16(sixteenths: i32) -> i64 {
    sine16(sixteenths + 90 * 16)
}

/// Whether the box `a` around (`ax`, `ay`) and the box `b` around
/// (`bx`, `by`) overlap. Boxes that only touch do not.
pub fn overlap(ax: i32, ay: i32, a: Half, bx: i32, by: i32, b: Half) -> bool {
    (ax - bx).abs() < a.w + b.w && (ay - by).abs() < a.h + b.h
}

/// Where a thing is and where it was before the last step, in 256ths of a
/// unit, so that the drawing can blend between the two.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Place {
    /// The position across.
    pub x: i32,
    /// The position down.
    pub y: i32,
    /// The position across before the last step.
    pub before_x: i32,
    /// The position down before the last step.
    pub before_y: i32,
}

impl Place {
    /// A place at (`x`, `y`) that has not moved.
    pub fn at(x: i32, y: i32) -> Place {
        Place { x, y, before_x: x, before_y: y }
    }

    /// Moves to (`x`, `y`), keeping where it was.
    pub fn move_to(&mut self, x: i32, y: i32) {
        self.before_x = self.x;
        self.before_y = self.y;
        self.x = x;
        self.y = y;
    }

    /// Moves by (`dx`, `dy`), keeping where it was.
    pub fn move_by(&mut self, dx: i32, dy: i32) {
        self.move_to(self.x + dx, self.y + dy);
    }

    /// Goes to (`x`, `y`) with no trail, as a drone that flies in again
    /// from the top does.
    pub fn jump_to(&mut self, x: i32, y: i32) {
        *self = Place::at(x, y);
    }

    /// The point `part` 256ths of the way from the last step's place to
    /// this one.
    pub fn between(&self, part: i32) -> (i32, i32) {
        let blend = |before: i32, now: i32| before + (now - before) * part / 256;
        (blend(self.before_x, self.x), blend(self.before_y, self.y))
    }

    /// The most the place moved across or down in the last step.
    pub fn last_move(&self) -> i32 {
        (self.x - self.before_x).abs().max((self.y - self.before_y).abs())
    }
}

/// The kinds of drone.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Kind {
    /// A coral chevron that dives fast and nearly straight.
    Dart,
    /// An amber diamond with a tail that weaves as it dives.
    Kite,
    /// A teal pod that splits into two Darts when it is shot down.
    Seed,
    /// A violet hexagon that takes two hits and stops halfway down.
    Prism,
}

impl Kind {
    /// The kinds, in the order of the design's table.
    pub const ALL: [Kind; 4] = [Kind::Dart, Kind::Kite, Kind::Seed, Kind::Prism];

    /// The letter a stage file draws the kind with.
    pub fn letter(self) -> char {
        match self {
            Kind::Dart => 'D',
            Kind::Kite => 'K',
            Kind::Seed => 'S',
            Kind::Prism => 'P',
        }
    }

    /// The kind a stage file's `letter` draws.
    pub fn from_letter(letter: char) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.letter() == letter)
    }

    /// The kind's name, as the reader says it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Dart => "Dart",
            Kind::Kite => "Kite",
            Kind::Seed => "Seed",
            Kind::Prism => "Prism",
        }
    }

    /// How many hits it takes to down one.
    pub fn hits(self) -> u8 {
        if self == Kind::Prism { 2 } else { 1 }
    }

    /// The points for downing one in its place in the formation.
    pub fn points_in_formation(self) -> u32 {
        match self {
            Kind::Dart => 30,
            Kind::Kite => 60,
            Kind::Seed => 90,
            Kind::Prism => 120,
        }
    }

    /// The points for downing one that is diving.
    pub fn points_diving(self) -> u32 {
        2 * self.points_in_formation()
    }

    /// The box in which a shot hits it: nearly its whole shape as the
    /// mockup page draws it (a Kite's tail does not count).
    pub fn half(self) -> Half {
        match self {
            Kind::Dart => Half::of(20, 15),
            Kind::Kite => Half::of(16, 22),
            Kind::Seed => Half::of(18, 20),
            Kind::Prism => Half::of(22, 26),
        }
    }
}

/// What a drone is doing.
#[derive(Clone, Debug)]
pub enum Mode {
    /// Flying in along an entry path.
    Entering(Walk),
    /// Waiting in its place in the formation.
    Formation,
    /// Diving at the ship.
    Diving(Dive),
    /// Flying in from the top to its place after a dive.
    Returning(Walk),
}

/// A drone.
#[derive(Clone, Debug)]
pub struct Drone {
    /// Which kind it is.
    pub kind: Kind,
    /// Where it is.
    pub place: Place,
    /// How many hits it still takes.
    pub hits_left: u8,
    /// Its place in the formation, as a row and a column; a Dart that a
    /// Seed split into has none and does not come back.
    pub slot: Option<(usize, usize)>,
    /// What it is doing.
    pub mode: Mode,
}

impl Drone {
    /// Whether the drone has taken a hit and cracked.
    pub fn is_cracked(&self) -> bool {
        self.hits_left < self.kind.hits()
    }

    /// Whether the drone is diving, which is when it scores double and
    /// may drop a capsule.
    pub fn is_diving(&self) -> bool {
        matches!(self.mode, Mode::Diving(_))
    }

    /// Whether a bolt at its place hits the drone.
    pub fn is_hit_by(&self, bolt: &Bolt) -> bool {
        overlap(bolt.place.x, bolt.place.y, BOLT, self.place.x, self.place.y, self.kind.half())
    }
}

/// A shot of the ship.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bolt {
    /// Where it is.
    pub place: Place,
    /// How far it moves across in a step.
    pub vx: i32,
    /// How far it moves down in a step, which is below 0 as it rises.
    pub vy: i32,
    /// The number of the volley it was fired in; at most a number of
    /// volleys may be in the air at once.
    pub volley: u32,
}

impl Bolt {
    /// A bolt fired from (`x`, `y`) at `degrees` from straight up.
    pub fn fired(x: i32, y: i32, degrees: i32, volley: u32) -> Bolt {
        let speed = i64::from(per_step(BOLT_SPEED));
        let vx = (speed * sine(degrees) / angles::ONE) as i32;
        let vy = -((speed * cosine(degrees) / angles::ONE) as i32);
        Bolt { place: Place::at(x, y), vx, vy, volley }
    }

    /// Moves one step.
    pub fn advance(&mut self) {
        self.place.move_by(self.vx, self.vy);
    }

    /// Whether the bolt has left the field.
    pub fn is_gone(&self) -> bool {
        let top = -(BOLT.h + MARGIN * UNIT);
        let out = |x: i32| !(-MARGIN * UNIT..=(FIELD_WIDTH + MARGIN) * UNIT).contains(&x);
        self.place.y < top || out(self.place.x)
    }
}

/// An enemy shot, a small diamond.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shot {
    /// Where it is.
    pub place: Place,
    /// How far it moves across in a step.
    pub vx: i32,
    /// How far it moves down in a step.
    pub vy: i32,
}

impl Shot {
    /// A shot from (`x`, `y`) going `degrees` from straight down (turning
    /// toward the right as the angle grows) at `speed` units a second.
    pub fn at_angle(x: i32, y: i32, degrees: i32, speed: i32) -> Shot {
        let step = i64::from(per_step(speed));
        let vx = (step * sine(degrees) / angles::ONE) as i32;
        let vy = (step * cosine(degrees) / angles::ONE) as i32;
        Shot { place: Place::at(x, y), vx, vy }
    }

    /// A shot from (`x`, `y`) aimed at (`target_x`, `target_y`), but never
    /// leaning more than [`MOST_LEAN`] from straight down.
    pub fn aimed(x: i32, y: i32, target_x: i32, target_y: i32, speed: i32) -> Shot {
        Shot::at_angle(x, y, signed_lean(target_x - x, target_y - y), speed)
    }

    /// Moves one step.
    pub fn advance(&mut self) {
        self.place.move_by(self.vx, self.vy);
    }

    /// Whether the shot has left the field.
    pub fn is_gone(&self) -> bool {
        let (x, y) = (self.place.x, self.place.y);
        let side = MARGIN * UNIT;
        y > (FIELD_HEIGHT + MARGIN) * UNIT
            || y < -side
            || x < -side
            || x > FIELD_WIDTH * UNIT + side
    }
}

/// The angle in whole degrees, from straight down and turning toward the
/// right, of a course that goes `across` and `down`, held to at most
/// [`MOST_LEAN`] either way. A target level with or above the shooter
/// gives straight down.
pub fn lean(across: i32, down: i32) -> i32 {
    if down <= 0 {
        return 0;
    }
    let (across, down) = (i64::from(across.abs()), i64::from(down));
    (1..=MOST_LEAN)
        .rev()
        .find(|&degrees| sine(degrees) * down <= across * cosine(degrees))
        .unwrap_or(0)
}

/// The signed lean of a course, with the sign of `across`.
pub fn signed_lean(across: i32, down: i32) -> i32 {
    lean(across, down) * across.signum()
}

/// A falling capsule's effect.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Power {
    /// Two shots side by side.
    Twin,
    /// Three shots in a fan.
    Fan,
    /// Four volleys in the air and a shot every 0.09 seconds.
    Rapid,
    /// Takes the next hit in place of the ship.
    Shield,
    /// One more life.
    Life,
}

impl Power {
    /// The powers, in the order the random numbers pick from, with the
    /// chance of each in a hundred.
    pub const WEIGHTS: [(Power, u32); 5] = [
        (Power::Twin, 30),
        (Power::Rapid, 25),
        (Power::Fan, 20),
        (Power::Shield, 17),
        (Power::Life, 8),
    ];

    /// The name the reader says, such as "Twin shot".
    pub fn name(self) -> &'static str {
        match self {
            Power::Twin => "Twin shot",
            Power::Fan => "Fan shot",
            Power::Rapid => "Rapid fire",
            Power::Shield => "Shield",
            Power::Life => "Extra life",
        }
    }
}

/// A capsule drifting down.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capsule {
    /// What it gives.
    pub power: Power,
    /// Where it is.
    pub place: Place,
}

impl Capsule {
    /// Moves one step.
    pub fn advance(&mut self) {
        self.place.move_by(0, per_step(CAPSULE_SPEED));
    }

    /// Whether the capsule has fallen past the foot of the field.
    pub fn is_gone(&self) -> bool {
        self.place.y > (FIELD_HEIGHT + CAPSULE.h / UNIT) * UNIT
    }
}

/// The ship.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ship {
    /// Where its middle is across, in 256ths of a unit.
    pub x: i32,
    /// Where it was before the last step.
    pub before_x: i32,
    /// Steps of protection left after a return, shown by a ring.
    pub protection: u32,
    /// Whether a Shield takes the next hit.
    pub shield: bool,
}

impl Ship {
    /// The middle of the ship's height, in 256ths of a unit.
    pub fn y(&self) -> i32 {
        SHIP_Y * UNIT
    }

    /// The least and most `x` the ship's middle may have.
    pub fn reach() -> (i32, i32) {
        (SHIP_WIDTH / 2 * UNIT, (FIELD_WIDTH - SHIP_WIDTH / 2) * UNIT)
    }

    /// Moves to `x` as far as the field allows, keeping where it was.
    pub fn move_to(&mut self, x: i32) {
        let (least, most) = Ship::reach();
        self.before_x = self.x;
        self.x = x.clamp(least, most);
    }

    /// Whether protection keeps the ship from harm.
    pub fn is_protected(&self) -> bool {
        self.protection > 0
    }

    /// Whether `shot` hits the ship: its middle is in the core and the
    /// ship is not protected.
    pub fn is_hit_by_shot(&self, shot: &Shot) -> bool {
        !self.is_protected()
            && overlap(shot.place.x, shot.place.y, SHOT_MIDDLE, self.x, self.y(), CORE)
    }

    /// Whether a drone's box touches the core and the ship is not
    /// protected.
    pub fn is_hit_by_drone(&self, drone: &Drone) -> bool {
        !self.is_protected()
            && overlap(drone.place.x, drone.place.y, drone.kind.half(), self.x, self.y(), CORE)
    }

    /// Whether the ship's whole shape touches `capsule`.
    pub fn catches(&self, capsule: &Capsule) -> bool {
        overlap(capsule.place.x, capsule.place.y, CAPSULE, self.x, self.y(), SHIP_SHAPE)
    }
}

impl Default for Ship {
    /// The ship in the middle of the field.
    fn default() -> Ship {
        let x = FIELD_WIDTH / 2 * UNIT;
        Ship { x, before_x: x, protection: 0, shield: false }
    }
}

/// Everything on the field but the drawing's stars and the boss.
#[derive(Clone, Debug, Default)]
pub struct World {
    /// The ship, which is out of play for a while after a lost life
    /// ([`crate::game::Game::is_ship_out`]).
    pub ship: Ship,
    /// The ship's shots in the air.
    pub bolts: Vec<Bolt>,
    /// The enemy's shots in the air.
    pub shots: Vec<Shot>,
    /// The drones.
    pub drones: Vec<Drone>,
    /// The capsules falling.
    pub capsules: Vec<Capsule>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drone(kind: Kind, x: i32, y: i32) -> Drone {
        Drone {
            kind,
            place: Place::at(x * UNIT, y * UNIT),
            hits_left: kind.hits(),
            slot: None,
            mode: Mode::Formation,
        }
    }

    fn bolt_at(x: i32, y: i32) -> Bolt {
        Bolt::fired(x, y, 0, 0)
    }

    #[test]
    fn the_ship_sits_where_the_mockup_page_draws_it() {
        let ship = Ship::default();
        assert_eq!(ship.y(), 528 * UNIT);
        assert_eq!(ship.y() - SHIP_SHAPE.h, 516 * UNIT);
        assert_eq!(ship.y() + SHIP_SHAPE.h, 540 * UNIT);
    }

    #[test]
    fn a_bolt_hits_each_kind_of_drone_across_nearly_its_whole_shape() {
        for kind in Kind::ALL {
            let half = kind.half();
            let target = drone(kind, 200, 100);
            let (wide, high) = (half.w / UNIT, half.h / UNIT);
            for (dx, dy, hits) in [
                (0, 0, true),
                (wide - 2, 0, true),
                (-(wide - 2), 0, true),
                (0, high - 2, true),
                (0, -(high - 2), true),
                (wide + 2, 0, false),
                (0, high + 8, false),
                (0, -(high + 8), false),
            ] {
                let bolt = bolt_at((200 + dx) * UNIT, (100 + dy) * UNIT);
                assert_eq!(target.is_hit_by(&bolt), hits, "{kind:?} at {dx}, {dy}");
            }
        }
    }

    #[test]
    fn a_bolt_hits_by_its_whole_length() {
        let target = drone(Kind::Dart, 200, 100);
        // The bolt's middle is 12 units below the Dart's middle, so only its
        // tip reaches the Dart's lower edge.
        assert!(target.is_hit_by(&bolt_at(200 * UNIT, 112 * UNIT)));
        assert!(!target.is_hit_by(&bolt_at(200 * UNIT, 114 * UNIT)));
    }

    #[test]
    fn the_drones_are_bigger_than_their_hit_boxes_by_only_a_little() {
        assert_eq!(Kind::Dart.half(), Half::of(20, 15));
        assert!(Kind::Prism.half().w > Kind::Dart.half().w);
        assert!(Kind::Kite.half().h > Kind::Kite.half().w);
    }

    #[test]
    fn a_bolt_that_only_touches_a_drone_misses_it() {
        let target = drone(Kind::Seed, 200, 100);
        let edge = target.kind.half().w + BOLT.w;
        assert!(!target.is_hit_by(&bolt_at(200 * UNIT + edge, 100 * UNIT)));
        assert!(target.is_hit_by(&bolt_at(200 * UNIT + edge - 1, 100 * UNIT)));
    }

    #[test]
    fn the_ships_core_is_hit_by_the_middle_of_a_shot_and_nothing_else() {
        let ship = Ship::default();
        let shot_at = |dx: i32, dy: i32| {
            let mut shot = Shot::at_angle(ship.x + dx * UNIT, ship.y() + dy * UNIT, 0, 200);
            shot.place = Place::at(ship.x + dx * UNIT, ship.y() + dy * UNIT);
            shot
        };
        assert!(ship.is_hit_by_shot(&shot_at(0, 0)));
        assert!(ship.is_hit_by_shot(&shot_at(6, 6)));
        // The shot's middle is 2 units wide each way and the core 5, so the
        // shot's centre may be 6 units out; at 7 the shot only brushes the
        // core with its drawn edge, and it is a miss.
        assert!(!ship.is_hit_by_shot(&shot_at(7, 0)));
        assert!(!ship.is_hit_by_shot(&shot_at(0, 7)));
        assert!(!ship.is_hit_by_shot(&shot_at(0, -7)));
        assert!(!ship.is_hit_by_shot(&shot_at(13, 0)));
        // A shot that passes a wing of the ship, 12 units from the middle.
        assert!(!ship.is_hit_by_shot(&shot_at(12, 3)));
    }

    #[test]
    fn protection_keeps_both_shots_and_drones_off_the_ship() {
        let mut ship = Ship::default();
        let shot = Shot::at_angle(ship.x, ship.y(), 0, 200);
        let diver = drone(Kind::Dart, ship.x / UNIT, SHIP_Y);
        assert!(ship.is_hit_by_shot(&shot));
        assert!(ship.is_hit_by_drone(&diver));
        ship.protection = 5;
        assert!(!ship.is_hit_by_shot(&shot));
        assert!(!ship.is_hit_by_drone(&diver));
    }

    #[test]
    fn a_diving_drone_touching_the_core_hits_and_one_beside_it_does_not() {
        let ship = Ship::default();
        let x = ship.x / UNIT;
        let wide = Kind::Dart.half().w + CORE.w;
        let near = drone(Kind::Dart, x, SHIP_Y - 12);
        assert!(ship.is_hit_by_drone(&near));
        let mut beside = drone(Kind::Dart, x, SHIP_Y);
        beside.place = Place::at(ship.x + wide, ship.y());
        assert!(!ship.is_hit_by_drone(&beside));
        beside.place = Place::at(ship.x + wide - 1, ship.y());
        assert!(ship.is_hit_by_drone(&beside));
        // Above the core by more than the sum of the half heights.
        let above = drone(Kind::Dart, x, SHIP_Y - 25);
        assert!(!ship.is_hit_by_drone(&above));
    }

    #[test]
    fn the_ship_catches_a_capsule_with_its_whole_shape() {
        let ship = Ship::default();
        let capsule = |dx: i32, dy: i32| Capsule {
            power: Power::Twin,
            place: Place::at(ship.x + dx * UNIT, ship.y() + dy * UNIT),
        };
        assert!(ship.catches(&capsule(0, 0)));
        assert!(ship.catches(&capsule(28, 0)));
        assert!(!ship.catches(&capsule(29, 0)));
        assert!(ship.catches(&capsule(0, -20)));
        assert!(!ship.catches(&capsule(0, -22)));
    }

    #[test]
    fn a_ship_cannot_leave_the_field() {
        let mut ship = Ship::default();
        ship.move_to(-5000);
        assert_eq!(ship.x, 14 * UNIT);
        ship.move_to(10_000_000);
        assert_eq!(ship.x, 406 * UNIT);
        assert_eq!(ship.before_x, 14 * UNIT);
    }

    #[test]
    fn a_place_keeps_where_it_was_and_blends_between() {
        let mut place = Place::at(1000, 2000);
        place.move_by(100, -50);
        assert_eq!((place.before_x, place.before_y), (1000, 2000));
        assert_eq!(place.between(0), (1000, 2000));
        assert_eq!(place.between(256), (1100, 1950));
        assert_eq!(place.between(128), (1050, 1975));
        assert_eq!(place.last_move(), 100);
        place.jump_to(5, 6);
        assert_eq!(place, Place::at(5, 6));
    }

    #[test]
    fn a_shot_aimed_at_a_far_target_leans_no_more_than_25_degrees() {
        let from = (200 * UNIT, 100 * UNIT);
        for across in [-500, -200, -60, -10, 0, 10, 60, 200, 500] {
            let shot = Shot::aimed(from.0, from.1, from.0 + across * UNIT, 520 * UNIT, 260);
            let lean = signed_lean(across, 420);
            assert!(lean.abs() <= MOST_LEAN);
            assert_eq!(lean.signum(), across.signum());
            assert_eq!(shot.vx.signum(), across.signum());
            assert!(shot.vy > 0);
            let ratio = i64::from(shot.vx.abs()) * 1000 / i64::from(shot.vy);
            assert!(ratio <= 480, "{ratio}");
        }
    }

    #[test]
    fn a_shot_aimed_inside_the_cone_goes_straight_to_the_target() {
        let (vx, vy) = {
            let shot = Shot::aimed(0, 0, 100 * UNIT, 400 * UNIT, 260);
            (i64::from(shot.vx), i64::from(shot.vy))
        };
        // 100 across and 400 down is about 14 degrees; the course stays
        // within a degree of the line to the target.
        let wanted = 100 * 1000 / 400;
        let got = vx * 1000 / vy;
        assert!((got - wanted).abs() <= 20, "{got} for {wanted}");
    }

    #[test]
    fn a_target_level_with_the_shooter_gets_a_shot_straight_down() {
        assert_eq!(lean(300, 0), 0);
        assert_eq!(lean(300, -40), 0);
        assert_eq!(lean(0, 400), 0);
    }

    #[test]
    fn a_shot_at_an_angle_has_the_speed_it_is_given() {
        for speed in [100, 260, 320] {
            for degrees in [0, 25, 90, 180, 270] {
                let shot = Shot::at_angle(0, 0, degrees, speed);
                let length = (i64::from(shot.vx).pow(2) + i64::from(shot.vy).pow(2)).isqrt();
                assert!((length - i64::from(per_step(speed))).abs() <= 1, "{speed} {degrees}");
            }
        }
    }

    #[test]
    fn a_fan_of_bolts_leans_twelve_degrees_to_each_side() {
        let left = Bolt::fired(0, 0, -FAN_ANGLE, 0);
        let right = Bolt::fired(0, 0, FAN_ANGLE, 0);
        let straight = Bolt::fired(0, 0, 0, 0);
        assert_eq!(left.vx, -right.vx);
        assert_eq!(straight.vx, 0);
        assert_eq!(straight.vy, -per_step(BOLT_SPEED));
        assert!(right.vx > 0 && right.vy > straight.vy);
        // tan 12 degrees is 0.2126.
        let ratio = i64::from(right.vx) * 10_000 / i64::from(-right.vy);
        assert!((ratio - 2126).abs() <= 30, "{ratio}");
    }

    #[test]
    fn nothing_moves_more_than_five_units_in_a_step() {
        let speeds = [
            BOLT_SPEED,
            CAPSULE_SPEED,
            crate::flight::ENTRY_SPEED,
            crate::flight::HOME_SPEED,
            crate::flight::DART_SPEED,
            crate::flight::KITE_SPEED,
            crate::flight::SEED_SPEED,
            crate::flight::PRISM_SPEED,
        ];
        for speed in speeds {
            assert!(per_step(speed) <= MOST_STEP, "{speed} units a second");
        }
        for angle in [0, FAN_ANGLE, -FAN_ANGLE] {
            let bolt = Bolt::fired(0, 0, angle, 0);
            assert!(bolt.vx.abs().max(bolt.vy.abs()) <= MOST_STEP);
        }
    }

    #[test]
    fn the_smallest_shot_and_drone_together_are_longer_than_a_step() {
        let smallest = Kind::ALL.iter().map(|kind| kind.half().h).min().unwrap_or(0);
        assert!(2 * (BOLT.h + smallest) > 2 * MOST_STEP);
    }

    #[test]
    fn the_sixteenths_of_a_degree_run_between_the_whole_degrees() {
        assert_eq!(sine16(0), 0);
        assert_eq!(sine16(16 * 30), sine(30));
        assert_eq!(sine16(8), sine(0) / 2 + sine(1) / 2);
        assert_eq!(cosine16(0), angles::ONE);
        assert_eq!(sine16(-16 * 30), -sine(30));
    }

    #[test]
    fn every_drone_has_its_points_and_hits_from_the_design() {
        let table = [(Kind::Dart, 30, 1), (Kind::Kite, 60, 1), (Kind::Seed, 90, 1)];
        for (kind, points, hits) in table {
            assert_eq!(kind.points_in_formation(), points);
            assert_eq!(kind.points_diving(), 2 * points);
            assert_eq!(kind.hits(), hits);
        }
        assert_eq!(Kind::Prism.points_in_formation(), 120);
        assert_eq!(Kind::Prism.points_diving(), 240);
        assert_eq!(Kind::Prism.hits(), 2);
        for kind in Kind::ALL {
            assert_eq!(Kind::from_letter(kind.letter()), Some(kind));
        }
        assert_eq!(Kind::from_letter('.'), None);
    }

    #[test]
    fn the_capsule_weights_add_up_to_a_hundred_with_the_design_split() {
        let total: u32 = Power::WEIGHTS.iter().map(|&(_, weight)| weight).sum();
        assert_eq!(total, 100);
        let weight = |power| Power::WEIGHTS.iter().find(|entry| entry.0 == power).map(|e| e.1);
        assert_eq!(weight(Power::Twin), Some(30));
        assert_eq!(weight(Power::Rapid), Some(25));
        assert_eq!(weight(Power::Fan), Some(20));
        assert_eq!(weight(Power::Shield), Some(17));
        assert_eq!(weight(Power::Life), Some(8));
    }

    #[test]
    fn shots_and_bolts_are_dropped_when_they_leave_the_field() {
        let mut bolt = bolt_at(200 * UNIT, 5 * UNIT);
        assert!(!bolt.is_gone());
        for _ in 0..80 {
            bolt.advance();
        }
        assert!(bolt.is_gone());
        let mut shot = Shot::at_angle(200 * UNIT, 540 * UNIT, 0, 300);
        assert!(!shot.is_gone());
        for _ in 0..40 {
            shot.advance();
        }
        assert!(shot.is_gone());
    }

    #[test]
    fn a_capsule_falls_a_unit_every_two_steps() {
        let mut capsule = Capsule { power: Power::Fan, place: Place::at(0, 0) };
        for _ in 0..240 {
            capsule.advance();
        }
        assert_eq!(capsule.place.y, 120 * UNIT);
    }
}
