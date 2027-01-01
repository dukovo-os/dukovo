// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The line down the middle of a snake, and the shapes laid along it.

use std::f64::consts::{PI, TAU};

use dukui::layout::{Path, Point, Vector};

/// How thick the tip of a tail is, as a part of the body.
const TIP: f64 = 0.28;
/// How far from its tip a tail is as thick as the body, in cells.
const TAPER: f64 = (1.0 - TIP) * 2.4;
/// How many straight pieces a bend is drawn as.
const BEND: u8 = 8;

/// A place on a snake's way.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    pub(super) at: Point,
    /// The way on, in radians.
    pub(super) angle: f64,
    /// How far along the way it is.
    pub(super) along: f64,
}

/// The way through `points`, its corners rounded by `radii`: the first for
/// the first corner and so on, the last for all others, and never by more
/// than half the way to the next corner.
pub(super) fn way(points: &[Point], radii: &[f64]) -> Vec<Spot> {
    let mut line: Vec<Point> = Vec::with_capacity(points.len() * 2);
    for (at, &here) in points.iter().enumerate() {
        let ends = at == 0 || at + 1 == points.len();
        let radius = radii.get(at.wrapping_sub(1)).or(radii.last()).copied().unwrap_or(0.0);
        if ends || !round_corner(&mut line, points, at, radius) {
            line.push(here);
        }
    }
    line.dedup_by(|a, b| length(between(*a, *b)) < 1e-6);
    let mut along = 0.0;
    let last = line.len().saturating_sub(1);
    (0..line.len())
        .map(|at| {
            // Where two pieces meet the way turns half with each.
            let (before, after) = (line[at.saturating_sub(1)], line[(at + 1).min(last)]);
            along += length(between(before, line[at]));
            let on = between(before, after);
            Spot { at: line[at], angle: on.y.atan2(on.x), along }
        })
        .collect()
}

fn between(from: Point, to: Point) -> Vector {
    Vector::new(to.x - from.x, to.y - from.y)
}

fn length(of: Vector) -> f64 {
    of.x.hypot(of.y)
}

/// Adds the bend at the point `at` of `points` to `line`, or says that the
/// way goes straight on there.
fn round_corner(line: &mut Vec<Point>, points: &[Point], at: usize, radius: f64) -> bool {
    let here = points[at];
    let (back, on) = (between(here, points[at - 1]), between(here, points[at + 1]));
    if (back.x * on.y - back.y * on.x).abs() < 1e-6 {
        return false;
    }
    // An end is all this corner's; the way to another corner is shared.
    let share = |way: Vector, end: bool| if end { length(way) } else { length(way) / 2.0 };
    let radius = radius.min(share(back, at == 1)).min(share(on, at + 2 == points.len()));
    let toward = |way: Vector| {
        let part = radius / length(way);
        here + Vector::new(way.x * part, way.y * part)
    };
    let (from, to) = (toward(back), toward(on));
    for part in 0..=BEND {
        let t = f64::from(part) / f64::from(BEND);
        let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * (1.0 - t) * t, t * t);
        line.push(Point::new(
            a * from.x + b * here.x + c * to.x,
            a * from.y + b * here.y + c * to.y,
        ));
    }
    true
}

/// The spot `along` the way, or none beyond its ends.
pub(super) fn spot(way: &[Spot], along: f64) -> Option<Spot> {
    let after = way.partition_point(|spot| spot.along < along);
    let (from, to) = (way.get(after.checked_sub(1)?)?, way.get(after)?);
    let part = (along - from.along) / (to.along - from.along).max(f64::MIN_POSITIVE);
    let by = between(from.at, to.at);
    let at = from.at + Vector::new(by.x * part, by.y * part);
    Some(Spot { at, angle: from.angle + turn(from.angle, to.angle) * part, along })
}

/// The shorter turn from one angle to another.
pub(super) fn turn(from: f64, to: f64) -> f64 {
    (to - from + PI).rem_euclid(TAU) - PI
}

/// How thick a body is `from_tip` of its tail, as a part of its full
/// thickness, with cells of `cell`.
pub(super) fn thick(from_tip: f64, cell: f64) -> f64 {
    (TIP + from_tip / (cell * 2.4)).min(1.0)
}

/// `way` with a spot where the tail is as thick as the body, so that its
/// outline bends there.
pub(super) fn with_taper(mut way: Vec<Spot>, cell: f64) -> Vec<Spot> {
    if let Some(end) = spot(&way, TAPER * cell) {
        let at = way.partition_point(|spot| spot.along < end.along);
        way.insert(at, end);
    }
    way
}

/// A stretch of a body.
#[derive(Clone, Copy)]
pub(super) struct Stretch<'a> {
    pub(super) way: &'a [Spot],
    /// Whether it begins with the tip of the tail.
    pub(super) tip: bool,
    pub(super) cell: f64,
}

impl Stretch<'_> {
    /// Its outline, `half` as wide on each side as it is full, and `more`
    /// beyond that.
    pub(super) fn outline(self, half: f64, more: f64) -> Path {
        let mut path = Path::new();
        let Some(first) = self.way.first() else { return path };
        let radius =
            |spot: &Spot| half * if self.tip { thick(spot.along, self.cell) } else { 1.0 } + more;
        let beside = |spot: &Spot, side: f64| {
            let radius = radius(spot) * side;
            spot.at + Vector::new(-spot.angle.sin() * radius, spot.angle.cos() * radius)
        };
        path.move_to(beside(first, 1.0));
        for spot in &self.way[1..] {
            path.line_to(beside(spot, 1.0));
        }
        for spot in self.way.iter().rev() {
            path.line_to(beside(spot, -1.0));
        }
        if self.tip {
            let radius = radius(first);
            path.arc_to(Vector::new(radius, radius), 0.0, false, false, beside(first, 1.0));
        }
        path.close();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_is_as_long_as_its_bends_let_it_be() {
        let points = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0)].map(|(x, y)| Point::new(x, y));
        let sharp = way(&points, &[0.0]);
        assert!((sharp.last().unwrap().along - 40.0).abs() < 1e-9);
        let round = way(&points, &[10.0]);
        let long = round.last().unwrap().along;
        // A bend cuts its corner: a little longer than the straight line
        // across it.
        assert!((34.0..37.0).contains(&long), "{long}");
        // Half way round it looks half way between both ways.
        let middle = spot(&round, long / 2.0).unwrap();
        assert!((middle.angle - PI / 4.0).abs() < 1e-3, "{middle:?}");
        assert!(spot(&round, long + 1.0).is_none());
    }

    #[test]
    fn a_turn_takes_the_shorter_way() {
        assert!((turn(0.75 * PI, -0.75 * PI) - 0.5 * PI).abs() < 1e-9);
        assert!((turn(0.0, 0.5 * PI) - 0.5 * PI).abs() < 1e-9);
    }
}
