// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The entry paths and the dives of Zenith Zappers' drones.
//!
//! A path is a few cubic curves whose control points are whole units. When
//! a drone is launched the curves are cut by de Casteljau's construction
//! into a table of points one unit apart, so a drone that moves one table
//! entry for each unit it travels flies at an even speed whatever the
//! shape of the curve. The lengths come from an integer square root and
//! nothing uses floating point, so a seed replays the same game on every
//! machine.
//!
//! A [`Route`] is that table, a [`Walk`] is a drone moving along one, and a
//! [`Dive`] is a walk built when a drone leaves its place: out in a swing,
//! down toward where the ship was, and out past the foot of the field, with
//! the marks where it fires. Each entry path has a mirror for the other
//! side; the mirror is built in the path's own frame and flipped at the
//! end, so the two always agree to the last 256th. When a drone flies a
//! strange course, look at the table of paths below and at the dive of its
//! kind in [`Dive::start`].

use crate::world::{FIELD_HEIGHT, FIELD_WIDTH, Kind, UNIT, per_step};

/// A point in 256ths of a unit.
pub type Point = (i32, i32);

/// A cubic curve of four control points.
pub type Curve = [Point; 4];

/// How many pieces each curve is cut into before its length is measured.
const SAMPLES: i64 = 128;
/// How fast a drone flies in along an entry path, in units a second.
pub const ENTRY_SPEED: i32 = 300;
/// How fast a drone flies in from the top to its place after a dive.
pub const HOME_SPEED: i32 = 255;
/// How fast a Dart dives, in units a second.
pub const DART_SPEED: i32 = 375;
/// How fast a Kite dives, in units a second.
pub const KITE_SPEED: i32 = 285;
/// How fast a Seed dives, in units a second.
pub const SEED_SPEED: i32 = 255;
/// How fast a Prism dives, in units a second.
pub const PRISM_SPEED: i32 = 195;
/// How long a Prism stops halfway, in steps.
pub const PRISM_PAUSE_STEPS: u32 = 144;
/// How far past the foot of the field a dive ends, in units.
pub const EXIT_DEPTH: i32 = 40;
/// How far from the sides of the field a dive keeps its drone, in units.
const SIDE_ROOM: i32 = 24;
/// Where a dive aims, in units from the top: above the ship's top edge.
const AIM_Y: i32 = 470;
/// How far above the field a drone starts its way home, in units.
const HOME_HEIGHT: i32 = 30;

/// A drone's way in: the curves of a path in units and the way the last
/// of them leads on to the drone's own place.
#[derive(Debug)]
pub struct PathDef {
    /// The name a stage file gives the path.
    pub name: &'static str,
    /// The curves, each starting where the one before ends, in units. The
    /// first starts outside the field.
    pub curves: &'static [[(i32, i32); 4]],
    /// Where, relative to its place, a drone's last curve comes from, in
    /// units: the drone settles in from that side.
    pub approach: (i32, i32),
}

/// Every entry path, in the order the stage files may name them. Each ends
/// below the formation, heading up, so that the last curve to a drone's
/// place never doubles back on itself.
pub static PATHS: [PathDef; 6] = [
    PathDef {
        name: "swoop",
        curves: &[
            [(-30, 60), (110, 30), (300, 70), (340, 200)],
            [(340, 200), (370, 310), (210, 340), (160, 250)],
        ],
        approach: (0, 56),
    },
    PathDef {
        name: "fall",
        curves: &[
            [(110, -30), (110, 140), (30, 180), (40, 280)],
            [(40, 280), (50, 340), (150, 330), (150, 260)],
        ],
        approach: (0, 60),
    },
    PathDef {
        name: "arch",
        curves: &[
            [(-30, 300), (10, 60), (210, -20), (320, 100)],
            [(320, 100), (380, 200), (330, 320), (260, 270)],
        ],
        approach: (-20, 56),
    },
    PathDef {
        name: "spiral",
        curves: &[
            [(-30, 40), (130, -10), (240, 70), (210, 160)],
            [(210, 160), (200, 300), (60, 340), (60, 270)],
        ],
        approach: (20, 56),
    },
    PathDef {
        name: "weave",
        curves: &[
            [(-30, 130), (80, 130), (80, 260), (190, 260)],
            [(190, 260), (300, 260), (300, 330), (250, 300)],
        ],
        approach: (0, 50),
    },
    PathDef {
        name: "crest",
        curves: &[
            [(300, -30), (300, 120), (120, 90), (120, 220)],
            [(120, 220), (120, 320), (320, 380), (330, 300)],
        ],
        approach: (-16, 60),
    },
];

/// The path a stage file names, if there is one.
pub fn path_named(name: &str) -> Option<&'static PathDef> {
    PATHS.iter().find(|path| path.name == name)
}

/// The point `k` of `d` of the way from `a` to `b`.
fn lerp(a: (i64, i64), b: (i64, i64), k: i64, d: i64) -> (i64, i64) {
    (a.0 + (b.0 - a.0) * k / d, a.1 + (b.1 - a.1) * k / d)
}

/// The point of `curve` `k` of [`SAMPLES`] of the way along it, by de
/// Casteljau's construction.
fn bezier(curve: &Curve, k: i64) -> (i64, i64) {
    let [a, b, c, d] = curve.map(|(x, y)| (i64::from(x), i64::from(y)));
    let (ab, bc, cd) = (lerp(a, b, k, SAMPLES), lerp(b, c, k, SAMPLES), lerp(c, d, k, SAMPLES));
    let (abc, bcd) = (lerp(ab, bc, k, SAMPLES), lerp(bc, cd, k, SAMPLES));
    lerp(abc, bcd, k, SAMPLES)
}

/// A table of points one unit apart, from where a flight starts to where
/// it ends.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Route {
    points: Vec<Point>,
}

impl Route {
    /// The table for `curves`, which join end to start.
    ///
    /// # Panics
    ///
    /// If there are no curves.
    pub fn from_curves(curves: &[Curve]) -> Route {
        let first = curves[0][0];
        let mut samples = vec![(i64::from(first.0), i64::from(first.1))];
        for curve in curves {
            samples.extend((1..=SAMPLES).map(|k| bezier(curve, k)));
        }
        let mut reach = vec![0_i64];
        let mut total = 0;
        for pair in samples.windows(2) {
            let (dx, dy) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            total += (dx * dx + dy * dy).isqrt();
            reach.push(total);
        }
        let unit = i64::from(UNIT);
        let pieces = ((total + unit / 2) / unit).max(1);
        let mut points = vec![first];
        let mut at = 0;
        for piece in 1..pieces {
            let wanted = total * piece / pieces;
            while reach[at + 1] <= wanted {
                at += 1;
            }
            let (from, to) = (samples[at], samples[at + 1]);
            let (along, length) = (wanted - reach[at], reach[at + 1] - reach[at]);
            let (x, y) = lerp(from, to, along, length);
            points.push((x as i32, y as i32));
        }
        points.push(curves[curves.len() - 1][3]);
        Route { points }
    }

    /// The way in along `path` to `slot` (in units), or along its mirror.
    pub fn enter(path: &PathDef, slot: (i32, i32), mirror: bool) -> Route {
        let flip = |(x, y): Point| if mirror { (FIELD_WIDTH * UNIT - x, y) } else { (x, y) };
        let scale = |(x, y): (i32, i32)| (x * UNIT, y * UNIT);
        let mut curves: Vec<Curve> = path.curves.iter().map(|curve| curve.map(scale)).collect();
        let slot = flip(scale(slot));
        let last = curves[curves.len() - 1];
        let (before, gate) = (last[2], last[3]);
        let leave = (2 * gate.0 - before.0, 2 * gate.1 - before.1);
        let (toward_x, toward_y) = scale(path.approach);
        curves.push([gate, leave, (slot.0 + toward_x, slot.1 + toward_y), slot]);
        let mut route = Route::from_curves(&curves);
        for point in &mut route.points {
            *point = flip(*point);
        }
        route
    }

    /// The way from above the field down to `slot` (in units), for a
    /// drone that dived and flies in again.
    pub fn home(slot: (i32, i32)) -> Route {
        let (x, y) = (slot.0 * UNIT, slot.1 * UNIT);
        let top = -HOME_HEIGHT * UNIT;
        Route::from_curves(&[[(x, top), (x, top + 60 * UNIT), (x, y - 50 * UNIT), (x, y)]])
    }

    /// The points, one unit apart.
    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// How far along the route its end is, as [`Walk::progress`] counts.
    pub fn length(&self) -> u32 {
        (self.points.len() as u32 - 1) * UNIT as u32
    }

    /// Where `progress` is on the route, which is counted in 256ths of a
    /// point; past the end it is the last point.
    pub fn at(&self, progress: u32) -> Point {
        let index = (progress / UNIT as u32) as usize;
        let Some(&from) = self.points.get(index) else {
            return self.points[self.points.len() - 1];
        };
        let Some(&to) = self.points.get(index + 1) else { return from };
        let part = i64::from(progress % UNIT as u32);
        let at = lerp(
            (i64::from(from.0), i64::from(from.1)),
            (i64::from(to.0), i64::from(to.1)),
            part,
            i64::from(UNIT),
        );
        (at.0 as i32, at.1 as i32)
    }
}

/// A drone moving along a route at an even speed.
#[derive(Clone, Debug)]
pub struct Walk {
    route: Route,
    progress: u32,
    speed: u32,
}

impl Walk {
    /// A walk along `route` at `speed` units a second, after the rise the
    /// round gives (a percentage of 100).
    pub fn new(route: Route, speed: i32, percent: i32) -> Walk {
        let speed = per_step(speed) * percent / 100;
        Walk { route, progress: 0, speed: speed as u32 }
    }

    /// Where the walk is.
    pub fn position(&self) -> Point {
        self.route.at(self.progress)
    }

    /// How far along the route the walk is, in 256ths of a point.
    pub fn progress(&self) -> u32 {
        self.progress
    }

    /// Whether the walk is at the end of its route.
    pub fn is_done(&self) -> bool {
        self.progress >= self.route.length()
    }

    /// The route the walk follows.
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// Moves one step along the route and says whether it is now at the
    /// end.
    pub fn advance(&mut self) -> bool {
        self.progress = (self.progress + self.speed).min(self.route.length());
        self.is_done()
    }
}

/// What a diving drone fires.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Volley {
    /// One shot aimed at the ship.
    One,
    /// Three shots, the middle one aimed at the ship.
    Fan,
}

/// What a step of a dive did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Flown {
    /// What the drone fires at the end of the step, if anything.
    pub fire: Option<Volley>,
    /// Whether the drone has left past the foot of the field.
    pub gone: bool,
}

/// A drone's dive from its place out past the foot of the field.
#[derive(Clone, Debug)]
pub struct Dive {
    walk: Walk,
    marks: Vec<u32>,
    pause_at: Option<u32>,
    pausing: u32,
}

impl Dive {
    /// The dive of a drone of `kind` that starts at `from` and goes toward
    /// `ship_x` (both in 256ths), swinging out to `side` (-1 left, 1
    /// right) first. `percent` is the round's speed, a percentage of 100.
    pub fn start(kind: Kind, from: Point, ship_x: i32, side: i32, percent: i32) -> Dive {
        let aim = (ship_x.clamp(SIDE_ROOM * UNIT, (FIELD_WIDTH - SIDE_ROOM) * UNIT), AIM_Y * UNIT);
        let bottom = (FIELD_HEIGHT + EXIT_DEPTH) * UNIT;
        let leave = (aim.0 + (aim.0 - from.0) / 2, bottom);
        let leave = (leave.0.clamp(SIDE_ROOM * UNIT, (FIELD_WIDTH - SIDE_ROOM) * UNIT), leave.1);
        let (curves, speed) = match kind {
            Kind::Dart => (dart_curves(from, aim, leave, side), DART_SPEED),
            Kind::Kite => (kite_curves(from, aim, leave, side), KITE_SPEED),
            Kind::Seed => (seed_curves(from, aim, leave, side), SEED_SPEED),
            Kind::Prism => (prism_curves(from, aim, leave, side), PRISM_SPEED),
        };
        let route = Route::from_curves(&curves);
        let length = route.length();
        let (marks, pause_at) = match kind {
            Kind::Dart => (vec![length * 30 / 100], None),
            Kind::Kite => (vec![length * 25 / 100, length * 50 / 100], None),
            Kind::Seed => (Vec::new(), None),
            Kind::Prism => (Vec::new(), Some(length * 35 / 100)),
        };
        Dive { walk: Walk::new(route, speed, percent), marks, pause_at, pausing: 0 }
    }

    /// Where the drone is.
    pub fn position(&self) -> Point {
        self.walk.position()
    }

    /// The walk the drone follows.
    pub fn walk(&self) -> &Walk {
        &self.walk
    }

    /// Moves one step.
    pub fn advance(&mut self) -> Flown {
        if self.pausing > 0 {
            self.pausing -= 1;
            let fire = (self.pausing == 0).then_some(Volley::Fan);
            return Flown { fire, gone: false };
        }
        let gone = self.walk.advance();
        let progress = self.walk.progress();
        if self.pause_at.is_some_and(|at| progress >= at) {
            self.pause_at = None;
            self.pausing = PRISM_PAUSE_STEPS;
        }
        let fire = (self.marks.first().is_some_and(|&mark| progress >= mark)).then(|| {
            self.marks.remove(0);
            Volley::One
        });
        Flown { fire, gone }
    }
}

fn along(from: Point, to: Point, part: i32, whole: i32) -> Point {
    (from.0 + (to.0 - from.0) * part / whole, from.1 + (to.1 - from.1) * part / whole)
}

fn shift((x, y): Point, dx: i32, dy: i32) -> Point {
    (x + dx * UNIT, y + dy * UNIT)
}

/// Fast and nearly straight: a short swing, then at the ship, then out.
fn dart_curves(from: Point, aim: Point, leave: Point, side: i32) -> Vec<Curve> {
    vec![
        [from, shift(from, side * 22, 70), shift(aim, 0, -150), aim],
        [aim, shift(aim, 0, 50), shift(leave, 0, -60), leave],
    ]
}

/// Weaving from side to side on the way down.
fn kite_curves(from: Point, aim: Point, leave: Point, side: i32) -> Vec<Curve> {
    let sway = |k: i32| {
        let level = along(from, aim, k, 4);
        let swing = if k % 2 == 1 { -side } else { side } * 48;
        let x = (level.0 + swing * UNIT).clamp(SIDE_ROOM * UNIT, (FIELD_WIDTH - SIDE_ROOM) * UNIT);
        (x, level.1)
    };
    let points = [from, sway(1), sway(2), sway(3), aim];
    let mut curves: Vec<Curve> = points
        .windows(2)
        .map(|pair| {
            let reach = (pair[1].1 - pair[0].1) / 3;
            [pair[0], (pair[0].0, pair[0].1 + reach), (pair[1].0, pair[1].1 - reach), pair[1]]
        })
        .collect();
    curves.push([aim, shift(aim, 0, 50), shift(leave, 0, -60), leave]);
    curves
}

/// A wide swing and then down.
fn seed_curves(from: Point, aim: Point, leave: Point, side: i32) -> Vec<Curve> {
    let wide =
        (from.0 + side * 56 * UNIT).clamp(SIDE_ROOM * UNIT, (FIELD_WIDTH - SIDE_ROOM) * UNIT);
    vec![
        [from, (wide, from.1 + 40 * UNIT), (wide, from.1 + 130 * UNIT), along(from, aim, 1, 2)],
        [along(from, aim, 1, 2), shift(aim, 0, -120), shift(aim, 0, -60), aim],
        [aim, shift(aim, 0, 50), shift(leave, 0, -60), leave],
    ]
}

/// A slow swing down to the middle of the field, where the Prism stops.
fn prism_curves(from: Point, aim: Point, leave: Point, side: i32) -> Vec<Curve> {
    let wide =
        (from.0 + side * 30 * UNIT).clamp(SIDE_ROOM * UNIT, (FIELD_WIDTH - SIDE_ROOM) * UNIT);
    vec![
        [from, (wide, from.1 + 60 * UNIT), shift(aim, 0, -240), shift(aim, 0, -150)],
        [shift(aim, 0, -150), shift(aim, 0, -90), shift(aim, 0, -40), aim],
        [aim, shift(aim, 0, 50), shift(leave, 0, -60), leave],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gap(a: Point, b: Point) -> i64 {
        let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
        (dx * dx + dy * dy).isqrt()
    }

    /// Every cell of the formation, which is where a drone may be sent.
    fn cells() -> impl Iterator<Item = (i32, i32)> {
        (0..5).flat_map(|row| (0..10).map(move |column| (48 + 36 * column, 64 + 30 * row)))
    }

    #[test]
    fn every_entry_path_ends_exactly_on_its_slot() {
        for path in &PATHS {
            for slot in cells() {
                for mirror in [false, true] {
                    let route = Route::enter(path, slot, mirror);
                    let end = route.points()[route.points().len() - 1];
                    assert_eq!(end, (slot.0 * UNIT, slot.1 * UNIT), "{}", path.name);
                }
            }
        }
    }

    #[test]
    fn a_mirror_is_the_path_turned_about_the_middle_of_the_field() {
        for path in &PATHS {
            for slot in cells().step_by(7) {
                let flat = Route::enter(path, slot, false);
                let turned = Route::enter(path, (FIELD_WIDTH - slot.0, slot.1), true);
                assert_eq!(flat.points().len(), turned.points().len(), "{}", path.name);
                for (a, b) in flat.points().iter().zip(turned.points()) {
                    assert_eq!((a.0, a.1), (FIELD_WIDTH * UNIT - b.0, b.1), "{}", path.name);
                }
            }
        }
    }

    #[test]
    fn the_points_of_a_route_are_one_unit_apart() {
        for path in &PATHS {
            for slot in cells().step_by(3) {
                let route = Route::enter(path, slot, false);
                for pair in route.points().windows(2) {
                    let distance = gap(pair[0], pair[1]);
                    assert!((distance - 256).abs() <= 3, "{}: {distance}", path.name);
                }
            }
        }
    }

    #[test]
    fn a_walk_covers_the_same_distance_every_step() {
        let route = Route::enter(&PATHS[0], (48, 64), false);
        let mut walk = Walk::new(route, ENTRY_SPEED, 100);
        let mut last = walk.position();
        for _ in 0..200 {
            walk.advance();
            let now = walk.position();
            let moved = gap(last, now);
            assert!((moved - 320).abs() <= 4, "{moved}");
            last = now;
        }
    }

    #[test]
    fn every_entry_path_starts_outside_the_field_and_keeps_above_the_ship() {
        for path in &PATHS {
            for slot in cells() {
                for mirror in [false, true] {
                    let route = Route::enter(path, slot, mirror);
                    let (x, y) = route.points()[0];
                    let outside = x < 0 || y < 0 || x > FIELD_WIDTH * UNIT;
                    assert!(outside, "{} starts inside the field", path.name);
                    for &(x, y) in route.points() {
                        assert!(y < 400 * UNIT, "{} dips to the ship's lane", path.name);
                        assert!(x > -80 * UNIT && x < (FIELD_WIDTH + 80) * UNIT, "{}", path.name);
                    }
                }
            }
        }
    }

    #[test]
    fn every_stage_file_path_name_finds_its_path() {
        for path in &PATHS {
            assert!(std::ptr::eq(path_named(path.name).unwrap(), path));
        }
        assert!(path_named("nowhere").is_none());
    }

    #[test]
    fn every_dive_leaves_past_the_foot_of_the_field_and_a_way_home_starts_above() {
        for kind in [Kind::Dart, Kind::Kite, Kind::Seed, Kind::Prism] {
            for from_x in [30, 120, 210, 300, 390] {
                for ship_x in [14, 100, 210, 330, 406] {
                    for side in [-1, 1] {
                        let from = (from_x * UNIT, 120 * UNIT);
                        let mut dive = Dive::start(kind, from, ship_x * UNIT, side, 100);
                        let mut steps = 0;
                        while !dive.advance().gone {
                            steps += 1;
                            assert!(steps < 20_000, "{kind:?} never leaves");
                        }
                        let (x, y) = dive.position();
                        assert!(y >= (FIELD_HEIGHT + 30) * UNIT, "{kind:?} ends at {y}");
                        assert!(x > 0 && x < FIELD_WIDTH * UNIT);
                    }
                }
            }
        }
        for column in 0..10 {
            let slot = (48 + 36 * column, 64);
            let route = Route::home(slot);
            assert!(route.points()[0].1 < 0);
            assert_eq!(route.points()[route.points().len() - 1], (slot.0 * UNIT, slot.1 * UNIT));
        }
    }

    #[test]
    fn a_dive_starts_exactly_where_its_drone_is() {
        let from = (100 * UNIT + 77, 90 * UNIT + 13);
        let dive = Dive::start(Kind::Kite, from, 200 * UNIT, 1, 100);
        assert_eq!(dive.position(), from);
    }

    #[test]
    fn a_dive_swings_away_from_the_ship_first() {
        let from = (200 * UNIT, 100 * UNIT);
        for kind in [Kind::Dart, Kind::Seed, Kind::Prism] {
            let mut left = Dive::start(kind, from, 200 * UNIT, -1, 100);
            let mut right = Dive::start(kind, from, 200 * UNIT, 1, 100);
            for _ in 0..120 {
                left.advance();
                right.advance();
            }
            assert!(left.position().0 < from.0 && right.position().0 > from.0, "{kind:?}");
        }
    }

    #[test]
    fn a_dart_fires_once_a_kite_twice_and_a_prism_stops_for_a_fan() {
        let from = (200 * UNIT, 100 * UNIT);
        let count = |kind| {
            let mut dive = Dive::start(kind, from, 200 * UNIT, 1, 100);
            let (mut ones, mut fans, mut stopped) = (0, 0, 0);
            loop {
                let before = dive.position();
                let flown = dive.advance();
                ones += usize::from(flown.fire == Some(Volley::One));
                fans += usize::from(flown.fire == Some(Volley::Fan));
                stopped += usize::from(dive.position() == before && !flown.gone);
                if flown.gone {
                    return (ones, fans, stopped);
                }
            }
        };
        assert_eq!(count(Kind::Dart), (1, 0, 0));
        assert_eq!(count(Kind::Kite), (2, 0, 0));
        assert_eq!(count(Kind::Seed), (0, 0, 0));
        let (ones, fans, stopped) = count(Kind::Prism);
        assert_eq!((ones, fans), (0, 1));
        assert_eq!(stopped, PRISM_PAUSE_STEPS as usize);
    }

    #[test]
    fn a_kite_weaves_to_both_sides_of_its_line() {
        let from = (200 * UNIT, 100 * UNIT);
        let mut dive = Dive::start(Kind::Kite, from, 200 * UNIT, 1, 100);
        let (mut left, mut right) = (false, false);
        while !dive.advance().gone {
            let x = dive.position().0;
            left |= x < 170 * UNIT;
            right |= x > 230 * UNIT;
        }
        assert!(left && right);
    }

    #[test]
    fn a_dart_is_faster_than_a_kite_a_seed_and_a_prism() {
        let from = (200 * UNIT, 100 * UNIT);
        let time = |kind| {
            let mut dive = Dive::start(kind, from, 200 * UNIT, 1, 100);
            (1..).find(|_| dive.advance().gone).unwrap_or(0)
        };
        let dart = time(Kind::Dart);
        for slower in [Kind::Kite, Kind::Seed, Kind::Prism] {
            assert!(dart < time(slower), "{slower:?}");
        }
        assert!(time(Kind::Prism) > time(Kind::Seed));
    }
}
