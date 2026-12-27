// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the night sky looks: [`Easel`] draws a [`Moment`] of a game in the
//! size, the display's scale and the colors it was set up for.
//!
//! The same easel serves the game's loop (`world`) and the pictures on the
//! pages. What a moment holds comes from [`crate::rules::seen::Seen`] and
//! from what the rules said had just happened, and nothing else is drawn.

mod bosses;
mod craft;
mod field;
mod figure;
mod kit;
mod look;
mod pen;
mod sky;

use std::f64::consts::{PI, TAU};

use dukui::layout::{Path, Point, Rect, Size, Vector};
use dukui::render::{Painter, Pose};
use dukui::style::Color;

pub(crate) use bosses::picture as boss_picture;
pub(crate) use craft::{capsule_picture, drone_picture, plain_drone, plain_ship, ship_picture};
pub(crate) use field::Field;
pub(crate) use figure::{Drawn, paint as paint_figure, places as figure_places};
pub(crate) use look::{Contrast, Look, PALETTE, sky_of};
pub(crate) use sky::{Planet, paint as paint_sky};

use bosses::State;
use kit::Kit;
use pen::{Dice, along, line, whole};

use crate::rules::seen::{Moving, Seen, SeenBoss, SeenDrone, SeenRing, SeenShip};
use crate::rules::{Kind, Place, Power, Turn};

/// What has just happened and is still seen. How far it is runs from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Glimpse<'a> {
    /// Something of `color` came down and bursts, `large` units wide.
    Burst { place: Place, color: Color, large: f64, part: f64 },
    /// A bolt met a ring or a shut part.
    Rang { place: Place, part: f64 },
    /// A capsule was caught, or the shield broke.
    Circle { place: Place, color: Color, part: f64 },
    /// The Zap from the ship to the drones it hit.
    Zap { places: &'a [Place], part: f64 },
}

/// A game as a frame shows it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment<'a> {
    pub(crate) seen: &'a Seen,
    /// How far the frame is from the last step but one to the last.
    pub(crate) part: f64,
    /// The seconds for which the near stars have drifted.
    pub(crate) drifted: f64,
    /// How far the figure's lines have joined up, from 0 to 1, and whether
    /// they do so in gold.
    pub(crate) joined: f64,
    pub(crate) gold: bool,
    pub(crate) glimpses: &'a [Glimpse<'a>],
    /// Whether nothing flies apart and grows.
    pub(crate) calm: bool,
}

/// The color a drone or a boss bursts in.
pub(crate) fn burst_color(kind: Kind) -> Color {
    PALETTE.drones.light(kind)
}

pub(crate) fn power_color(power: Power) -> Color {
    PALETTE.powers.of(power)
}

/// The kept pictures for one size of the field and one look.
pub(crate) struct Easel {
    field: Field,
    look: Look,
    outlined: bool,
    kit: Kit,
}

impl Easel {
    /// That for the field in `view`. Whatever is dangerous has a white edge
    /// if `outlined`.
    pub(crate) fn new(field: Field, look: Look, outlined: bool, boss: Option<&SeenBoss>) -> Easel {
        Easel { field, look, outlined, kit: Kit::new(field.grain(), look, outlined, boss) }
    }

    /// Whether it is set up for this.
    pub(crate) fn fits(
        &self,
        field: &Field,
        look: Look,
        outlined: bool,
        boss: Option<&SeenBoss>,
    ) -> bool {
        let has_boss = boss.is_none_or(|boss| self.kit.boss() == Some(boss.boss));
        self.field == *field && self.look == look && self.outlined == outlined && has_boss
    }

    pub(crate) fn field(&self) -> &Field {
        &self.field
    }

    pub(crate) fn look(&self) -> Look {
        self.look
    }

    /// Draws `moment`.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let (field, seen) = (&self.field, moment.seen);
        let night = self.look == Look::Night;
        let key = (night, night.then_some(seen.stage), field.key());
        painter.backdrop(key, |painter| self.backdrop(painter, seen.stage));
        self.drifting(painter, moment.drifted, seen.stage);
        // What comes from beyond the sides appears at the field's edge, in
        // every window alike.
        painter.clip(&field.within(), |painter| {
            self.figure(painter, moment);
            if let Some(boss) = &seen.boss {
                self.boss(painter, boss, moment.part);
            }
            for (power, at) in &seen.capsules {
                let at = field.between(*at, moment.part);
                painter.sprite(self.kit.capsule(*power), Pose::at(at));
            }
            for drone in &seen.drones {
                self.drone(painter, drone, moment.part);
            }
            let lights = self.kit.lights.as_ref();
            for bolt in &seen.bolts {
                let pose = Pose::at(field.between(*bolt, moment.part));
                if let Some(lights) = lights {
                    painter.sprite(&lights.bolt, pose.as_light());
                }
                painter.sprite(&self.kit.bolt, pose);
            }
            for glimpse in moment.glimpses {
                self.glimpse(painter, *glimpse, moment.calm);
            }
            // Last, so that light never hides the ship nor what can hit it.
            if let Some(ship) = &seen.ship {
                self.ship(painter, ship, moment.part);
            }
            for shot in &seen.shots {
                painter.sprite(&self.kit.shot, Pose::at(field.between(*shot, moment.part)));
            }
        });
    }

    /// The sky with its planet, and the field's sides on it.
    fn backdrop(&self, painter: &mut Painter<'_>, stage: u8) {
        let (view, place) = (self.field.view, self.field.place());
        let sides = [
            (
                place.origin.x,
                Rect::new(Point::new(0.0, 0.0), Size::new(place.origin.x, view.height)),
            ),
            (
                place.right(),
                Rect::new(
                    Point::new(place.right(), 0.0),
                    Size::new((view.width - place.right()).max(0.0), view.height),
                ),
            ),
        ];
        let wide = place.origin.x > 1.0;
        match self.look {
            Look::Contrast(colors) => {
                painter.fill(&whole(view), colors.ground);
                for (edge, _) in sides.iter().filter(|_| wide) {
                    let side = Rect::new(Point::new(edge - 1.0, 0.0), Size::new(2.0, view.height));
                    painter.fill(&side, colors.ink);
                }
            }
            Look::Night => {
                let planet = Some(Planet::below(view));
                let seed = 20 + u32::from(stage);
                paint_sky(painter, &PALETTE, sky_of(stage), view, (seed, planet, false));
                for (edge, beyond) in sides.iter().filter(|_| wide) {
                    painter.fill(beyond, PALETTE.stars.beyond.with_alpha(0.42));
                    let fades = [0.0, 0.55, 0.0].map(|alpha| PALETTE.stars.side.with_alpha(alpha));
                    let side = Rect::new(Point::new(edge - 0.7, 0.0), Size::new(1.4, view.height));
                    painter.fill(&side, along((0.0, 0.0), (0.0, view.height), &fades));
                }
            }
        }
    }

    /// The near stars, each on whole pixels, so that one that hasn't moved
    /// by one isn't drawn again.
    fn drifting(&self, painter: &mut Painter<'_>, seconds: f64, stage: u8) {
        let Some(near) = &self.kit.near else { return };
        let (view, scale) = (self.field.view, near.scale());
        let mut dice = Dice::new(700 + u32::from(stage));
        for _ in 0..sky::drifting(view) {
            let (x, from, size) = (dice.part() * view.width, dice.part(), 0.5 + dice.part() * 0.6);
            let beyond = view.height + 28.0;
            // The larger it is, the nearer it is and the faster it goes by.
            let y = (from * beyond + seconds * 9.0 * size).rem_euclid(beyond) - 14.0;
            let whole = |length: f64| (length * scale).round() / scale;
            let pose = Pose::at(Point::new(whole(x), whole(y))).sized(size).faded(0.8);
            painter.sprite(near, pose);
        }
    }

    /// The figure: its lines, faint until they join up, and its stars.
    fn figure(&self, painter: &mut Painter<'_>, moment: &Moment<'_>) {
        let (seen, unit) = (moment.seen, self.field.unit());
        let (faint, joined) = match self.look {
            Look::Night if moment.gold => (PALETTE.stars.figure, PALETTE.stars.gold),
            Look::Night => (PALETTE.stars.figure, PALETTE.stars.figure),
            Look::Contrast(colors) => (colors.ink, colors.ink),
        };
        let count = seen.lines.len().max(1) as f64;
        for (number, &(from, to)) in seen.lines.iter().enumerate() {
            let ends = [from, to].map(|star| seen.stars.get(usize::from(star)));
            let [Some(from), Some(to)] = ends else { continue };
            let [from, to] = [from, to].map(|star| self.field.at(star.place));
            painter.part(("line", number), |painter| {
                painter.stroke(&straight(from, to), faint.with_alpha(0.24), &line(1.2 * unit));
            });
            // One line after the other, each from its first star.
            let done = (moment.joined * count - number as f64).clamp(0.0, 1.0);
            if done > 0.0 {
                let to = from + (to - from) * done;
                let path = straight(from, to);
                painter.part(("joined", number), |painter| {
                    painter.stroke(&path, joined.with_alpha(0.25), &line(6.0 * unit));
                    painter.stroke(&path, joined, &line(1.8 * unit));
                });
            }
        }
        let away: Vec<Option<u8>> = seen.drones.iter().map(|drone| drone.star).collect();
        for (number, star) in seen.stars.iter().enumerate() {
            let is_away = || !away.contains(&u8::try_from(number).ok());
            let sprite = if star.lit {
                &self.kit.lit
            } else if star.is_star || is_away() {
                &self.kit.faint
            } else {
                continue;
            };
            painter.sprite(sprite, Pose::at(self.field.at(star.place)));
        }
    }

    /// The ring round the ship at `at` that closes before a game goes on, of
    /// which `left` is left.
    pub(crate) fn ring(&self, painter: &mut Painter<'_>, at: Point, left: f64) {
        let unit = self.field.unit();
        let color = match self.look {
            Look::Night => PALETTE.stars.lit,
            Look::Contrast(colors) => colors.ink,
        };
        let top = -PI / 2.0;
        let ring = pen::arc(46.0, top, top + TAU * left.clamp(0.0, 1.0));
        painter.part("ring", |painter| {
            craft::pictured(painter, at, unit, |painter| {
                painter.stroke(&ring, color, &line(3.0));
            });
        });
    }

    fn ship(&self, painter: &mut Painter<'_>, ship: &SeenShip, part: f64) {
        let at = self.field.between(ship.at, part);
        // A ship that has just come back is not quite there: it can't be hit
        // and gets there evenly.
        let there = 1.0 - 0.6 * f32::from(ship.cover) / 255.0;
        if ship.cover > 0 {
            let covered = f32::from(ship.cover) / 255.0 * 0.7;
            painter.sprite(&self.kit.light, Pose::at(at).sized(1.2).faded(covered).as_light());
        }
        if let Some(lights) = &self.kit.lights {
            let ((aside, down), _) = craft::ENGINES;
            let engines = at + Vector::new(aside, down) * self.field.unit();
            painter.sprite(&lights.engines, Pose::at(engines).faded(there).as_light());
        }
        painter.sprite(&self.kit.ship, Pose::at(at).faded(there));
        if ship.shield {
            painter.sprite(&self.kit.shield, Pose::at(at));
        }
    }

    fn drone(&self, painter: &mut Painter<'_>, drone: &SeenDrone, part: f64) {
        let at = self.field.between(drone.at, part);
        let turn = heading(drone.at) * f64::from(drone.turned) / 255.0;
        painter.sprite(self.kit.drone(drone.kind, drone.dives), Pose::at(at).turned(turn));
        if drone.cracked {
            painter.sprite(&self.kit.cracks, Pose::at(at).turned(turn));
        }
        if drone.bright > 0 {
            let pose = Pose::at(at).turned(turn).faded(f32::from(drone.bright) / 255.0 * 0.85);
            painter.sprite(self.kit.bright(drone.kind), pose);
        }
    }

    fn boss(&self, painter: &mut Painter<'_>, boss: &SeenBoss, part: f64) {
        let field = &self.field;
        let middle = field.between(boss.at, part);
        if let Some(gap) = &boss.gap {
            let half = f64::from(gap.width) / f64::from(Place::UNIT) / 2.0 * field.unit();
            self.gap(painter, field.at(gap.place), half, f32::from(gap.bright) / 255.0);
        }
        if let Some(body) = self.kit.body() {
            painter.sprite(body, Pose::at(middle));
        }
        for (number, ring) in boss.rings.iter().enumerate() {
            let (Some(sprite), Some(turn)) = (self.kit.ring(number), turned(ring, part)) else {
                continue;
            };
            painter.sprite(sprite, Pose::at(middle).turned(turn));
        }
        for piece in boss.parts.iter().filter(|piece| piece.left > 0) {
            let at = field.between(piece.at, part);
            let state = if piece.open { State::Open } else { State::Shut };
            let bright = f32::from(piece.bright) / 255.0 * 0.85;
            let shown = [(state, 1.0), (State::Bright, bright)];
            for (state, strength) in shown.into_iter().filter(|(_, strength)| *strength > 0.0) {
                if let Some(sprite) = self.kit.part(piece.part, state) {
                    painter.sprite(sprite, Pose::at(at).faded(strength));
                }
            }
        }
    }

    /// Where the next thread of the Loom lets the ship through: two marks
    /// and a light between them.
    fn gap(&self, painter: &mut Painter<'_>, at: Point, half: f64, bright: f32) {
        let unit = self.field.unit();
        let color = match self.look {
            Look::Night => PALETTE.ship.shield,
            Look::Contrast(colors) => colors.ink,
        };
        painter.part("gap", |painter| {
            painter.opacity(bright, |painter| {
                let size = Size::new(2.0 * half, 60.0 * unit);
                let light = Rect::new(at + Vector::new(-half, 0.0), size);
                let fades = [0.4, 0.0].map(|alpha| color.with_alpha(alpha));
                painter.fill(&light, along((0.0, at.y), (0.0, at.y + size.height), &fades));
                for side in [-half, half] {
                    let top = at + Vector::new(side, -4.0 * unit);
                    let foot = top + Vector::new(0.0, 26.0 * unit);
                    painter.stroke(&straight(top, foot), color, &line(2.5 * unit));
                }
            });
        });
    }

    fn glimpse(&self, painter: &mut Painter<'_>, glimpse: Glimpse<'_>, calm: bool) {
        let kit = &self.kit;
        let night = self.look == Look::Night;
        let tinted = |color: Color| if night { color } else { self.look.points() };
        match glimpse {
            Glimpse::Burst { place, color, large, part } => {
                let (at, left) = (self.field.at(place), (1.0 - part) as f32);
                let color = tinted(color);
                // The light is as large as it gets at once and only fades.
                let grown = if calm { 1.0 } else { 0.7 + 0.5 * part };
                let light = Pose::at(at).sized(large * 1.9 / 32.0 * grown).tinted(color);
                painter.sprite(&kit.light, light.faded(left * left).as_light());
                if !calm && night {
                    self.splinters(painter, (at, place), color, large, part);
                }
            }
            Glimpse::Rang { place, part } => {
                let left = (1.0 - part) as f32 * 0.8;
                let pose = Pose::at(self.field.at(place)).sized(0.35).faded(left);
                painter.sprite(&kit.light, pose.as_light());
            }
            Glimpse::Circle { place, color, part } => {
                let grown = if calm { 1.0 } else { 0.8 + 0.7 * part };
                let pose = Pose::at(self.field.at(place)).sized(grown).tinted(tinted(color));
                painter.sprite(&kit.shield, pose.faded((1.0 - part) as f32));
            }
            Glimpse::Zap { places, part } => self.zap(painter, places, part),
        }
    }

    /// Splinters that fly from `at`, the same ones in every frame.
    fn splinters(
        &self,
        painter: &mut Painter<'_>,
        (at, place): (Point, Place),
        color: Color,
        large: f64,
        part: f64,
    ) {
        let mut dice = Dice::new(place.x.unsigned_abs() ^ place.y.unsigned_abs());
        let unit = self.field.unit();
        let color = Color::mix(color, Color::rgb8(255, 255, 255), 0.5);
        // Fast at first, and slower as they fade.
        let out = 1.0 - (1.0 - part) * (1.0 - part);
        for number in 0..10_u32 {
            let angle = (f64::from(number) + dice.part() * 0.6) * TAU / 10.0;
            let far = large * (0.35 + (0.5 + dice.part() * 0.9) * out) * unit;
            let to = at + Vector::new(angle.sin() * far, -angle.cos() * far);
            let pose = Pose::at(to).turned(angle).tinted(color);
            painter.sprite(&self.kit.splinter, pose.faded(((1.0 - part) * 0.9) as f32));
        }
    }

    /// The Zap: a jagged bolt that leaps from place to place, brightest at
    /// once and fading evenly, with light at each drone it hit.
    fn zap(&self, painter: &mut Painter<'_>, places: &[Place], part: f64) {
        let unit = self.field.unit();
        let places: Vec<Point> = places.iter().map(|&place| self.field.at(place)).collect();
        let path = jagged(&places, unit);
        let strength = ((1.0 - part) * 1.6).min(1.0) as f32;
        let ([light, pale], white) = (PALETTE.ship.zap, PALETTE.line.white);
        let strokes: &[(Color, f64)] = match self.look {
            // The light is many faint lines over one another, so that no
            // edge of one is seen.
            Look::Night => &[
                (light.with_alpha(0.05), 30.0),
                (light.with_alpha(0.08), 25.0),
                (light.with_alpha(0.13), 20.5),
                (light.with_alpha(0.17), 16.0),
                (light.with_alpha(0.21), 11.5),
                (light.with_alpha(0.24), 7.0),
                (pale, 4.5),
                (white, 2.0),
            ],
            Look::Contrast(colors) => &[(colors.ground, 9.0), (colors.ink, 5.0)],
        };
        painter.part("zap", |painter| {
            painter.opacity(strength, |painter| {
                for (color, width) in strokes {
                    painter.stroke(&path, *color, &line(width * unit));
                }
            });
        });
    }
}

fn straight(from: Point, to: Point) -> Path {
    let mut path = Path::new();
    path.move_to(from);
    path.line_to(to);
    path
}

/// How far the way of `moving` is turned from straight down, clockwise.
fn heading(moving: Moving) -> f64 {
    let (x, y) = (moving.place.x - moving.before.x, moving.place.y - moving.before.y);
    if x == 0 && y == 0 { 0.0 } else { f64::from(-x).atan2(f64::from(y)) }
}

/// How far a ring is turned clockwise `part` of the way through its step.
/// The rules turn it the other way round, from straight down to the right.
fn turned(ring: &SeenRing, part: f64) -> Option<f64> {
    let angle = |turn: Turn| f64::from(turn.0) / 4_294_967_296.0 * TAU;
    // A turn of more than half goes back by the rest.
    let by = angle(ring.by);
    let by = if by > PI { by - TAU } else { by };
    Some(by * (1.0 - part) - angle(*ring.gaps.first()?))
}

/// A jagged line through `places`: each leap swerves, the same way in each
/// frame.
fn jagged(places: &[Point], unit: f64) -> Path {
    let mut path = Path::new();
    let mut dice = Dice::new(places.len() as u32 + 5);
    let Some(&first) = places.first() else { return path };
    path.move_to(first);
    for pair in places.windows(2) {
        let way = pair[1] - pair[0];
        let length = way.x.hypot(way.y).max(1.0);
        let across = Vector::new(-way.y / length, way.x / length);
        let bends = (length / (32.0 * unit)).ceil().clamp(2.0, 14.0);
        let mut number = 1.0;
        while number < bends {
            let aside = (dice.part() - 0.5) * 24.0 * unit;
            path.line_to(pair[0] + way * (number / bends) + across * aside);
            number += 1.0;
        }
        path.line_to(pair[1]);
    }
    path
}
