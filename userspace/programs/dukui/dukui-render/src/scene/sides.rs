// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far to each side a thing reaches in each few rows of pixels, for a
//! frame to draw no more again than the thing touched: the box round a line
//! that runs aslant, or round a sprite that is turned, is mostly empty.
//!
//! [`Sides`] stands for an outline by straight lines, all of it between
//! them. When something leaves a trace behind it as it moves, look at the
//! lines here first, and at the box the item was recorded with next.

use vello_common::kurbo::{BezPath, CubicBez, ParamCurve, PathEl, Point, QuadBez, Rect};

use super::{Bounds, Geometry, Item, Posed};
use crate::damage::SPOT;

/// The most bands of rows a thing is cut into: more tell its outline only a
/// little better, and each is a rectangle to draw.
const MOST_BANDS: u32 = 16;

/// The outline of a thing that its box tells badly.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Sides<'i> {
    /// A shape's own.
    Path(&'i BezPath),
    /// The corners of what a turned sprite draws, one after another.
    Corners([Point; 4]),
}

impl Item {
    /// Its sides, in the scene's pixels, unless its box is as good.
    pub(crate) fn sides(&self) -> Option<Sides<'_>> {
        match self {
            Self::Fill(fill, _) => match &fill.geometry {
                Geometry::Path(path) if path.is_finite() => Some(Sides::Path(path)),
                _ => None,
            },
            Self::Sprite(posed, _) => posed.corners().map(Sides::Corners),
            _ => None,
        }
    }
}

impl Posed {
    /// The corners of what it draws, if it is turned.
    fn corners(&self) -> Option<[Point; 4]> {
        let [_, aslant, across, ..] = self.to_scene.as_coeffs();
        if aslant == 0.0 && across == 0.0 {
            return None;
        }
        let Rect { x0, y0, x1, y1 } = self.drawn();
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let corners = corners.map(|corner| self.to_scene * Point::from(corner));
        corners.iter().all(|corner| corner.is_finite()).then_some(corners)
    }
}

impl Sides<'_> {
    /// Calls `mark` with the pixels it touches of each band of rows, within
    /// `bounds`, when it is drawn moved by `by`. Bands begin at the same rows
    /// for all things of a size, so that where one was and where it is now
    /// are told by the same ones.
    pub(crate) fn bands(self, bounds: Bounds, by: (i32, i32), mut mark: impl FnMut(Bounds)) {
        let squares = bounds.height().div_ceil(MOST_BANDS * u32::from(SPOT)).next_power_of_two();
        let high = i32::from(SPOT) * i32::try_from(squares).unwrap_or(1);
        let first = bounds.y0.div_euclid(high);
        let count = bounds.y1.div_euclid(high) - first + 1;
        let mut reached = vec![None; usize::try_from(count).unwrap_or(0)];
        let mut line = |from: Point, to: Point| {
            let (from, to) = if from.y <= to.y { (from, to) } else { (to, from) };
            let steep = (to.x - from.x) / (to.y - from.y);
            for (band, reached) in (first..).zip(&mut reached) {
                // One pixel more each way is what smooth edges take.
                let top = f64::from(band * high) - f64::from(by.1) - 1.0;
                let bottom = top + f64::from(high + 2);
                if to.y < top || from.y > bottom {
                    continue;
                }
                let at = |y: f64| from.x + (y - from.y) * steep;
                let one = if from.y < top { at(top) } else { from.x };
                let other = if to.y > bottom { at(bottom) } else { to.x };
                let (left, right) = reached.unwrap_or((one, one));
                *reached = Some((left.min(one).min(other), right.max(one).max(other)));
            }
        };
        match self {
            Self::Path(path) => lines(path, line),
            Self::Corners(corners) => {
                for (number, corner) in corners.iter().enumerate() {
                    line(*corner, corners[(number + 1) % corners.len()]);
                }
            }
        }
        for (band, reached) in (first..).zip(reached) {
            let Some((left, right)) = reached else { continue };
            let sides = Bounds::around(Rect::new(left, 0.0, right, 0.0)).shifted(by.0, 0);
            let touched = Bounds { y0: band * high, y1: (band + 1) * high, ..sides };
            mark(touched.intersect(bounds));
        }
    }
}

/// Calls `line` with straight lines that hold all of `path`, closed as it is
/// to be filled.
fn lines(path: &BezPath, mut line: impl FnMut(Point, Point)) {
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    for element in path {
        match element {
            PathEl::MoveTo(to) => {
                line(last, start);
                (start, last) = (to, to);
            }
            PathEl::LineTo(to) => {
                line(last, to);
                last = to;
            }
            PathEl::QuadTo(by, to) => {
                curve(QuadBez::new(last, by, to).raise(), &mut line);
                last = to;
            }
            PathEl::CurveTo(by, then, to) => {
                curve(CubicBez::new(last, by, then, to), &mut line);
                last = to;
            }
            PathEl::ClosePath => {
                line(last, start);
                last = start;
            }
        }
    }
    line(last, start);
}

/// Calls `line` with those that hold `curve`: it lies between its four
/// points, and closely so in each half of its halves.
fn curve(curve: CubicBez, line: &mut impl FnMut(Point, Point)) {
    let (one, other) = curve.subdivide();
    for part in [one, other].map(|half| half.subdivide()).into_iter().flat_map(<[_; 2]>::from) {
        let points = [part.p0, part.p1, part.p2, part.p3];
        for (number, from) in points.iter().enumerate() {
            points[number + 1..].iter().for_each(|to| line(*from, *to));
        }
    }
}

#[cfg(test)]
mod tests {
    use vello_common::fearless_simd::Level;

    use super::super::Scene;
    use super::*;
    use crate::color::Color;
    use crate::geometry::{self, Circle, Size};
    use crate::painter::Painter;
    use crate::sprite::{Pose, Sprite};
    use crate::tiles::{CallingThread, Pixels, Renderer};

    /// Checks that the bands of `sprite` in `pose` hold all it draws, and
    /// returns their share of the box round it.
    fn share(sprite: &Sprite, pose: Pose) -> f64 {
        const SIDE: u16 = 160;
        let mut scene = Scene::new(1.0);
        let size = Size::new(SIDE.into(), SIDE.into());
        let view = geometry::Rect::new(geometry::Point::new(0.0, 0.0), size);
        Painter::new(&mut scene, view).sprite(sprite, pose);
        let mut data = vec![0; usize::from(SIDE) * usize::from(SIDE) * 4];
        let mut pixels = Pixels::new(&mut data, SIDE, SIDE, usize::from(SIDE) * 4).unwrap();
        let renderer = Renderer::with_level(Level::fallback());
        renderer.draw(&scene, &mut pixels, None, &CallingThread);
        let item = &scene.items()[0];
        let mut bands = Vec::new();
        match item.sides() {
            Some(sides) => sides.bands(item.bounds(), (0, 0), |band| bands.push(band)),
            None => bands.push(item.bounds()),
        }
        let area = |bounds: &Bounds| f64::from(bounds.width()) * f64::from(bounds.height());
        for (at, pixel) in data.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (at % usize::from(SIDE), at / usize::from(SIDE));
            let (x, y) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
            let holds = |band: &Bounds| band.meets(Bounds { x0: x, y0: y, x1: x + 1, y1: y + 1 });
            assert!(*pixel == [0; 4] || bands.iter().any(holds), "({x}, {y}) in {pose:?}");
        }
        bands.iter().map(area).sum::<f64>() / area(&item.bounds())
    }

    #[test]
    fn what_a_sprite_draws_is_in_its_bands_however_it_is_posed() {
        let box_of =
            |draw: &dyn Fn(&mut Painter<'_>)| Sprite::draw(Size::new(90.0, 90.0), 1.0, draw);
        let color = Color::hex("#ffffff");
        let middle = geometry::Point::new(45.0, 45.0);
        let bar = box_of(&|painter| {
            let place = geometry::Rect::new(geometry::Point::new(5.0, 38.0), Size::new(80.0, 14.0));
            painter.fill(&place, color);
        });
        let faded = box_of(&|painter| {
            painter.opacity(0.5, |painter| {
                painter.blur(2.0, |painter| painter.fill(&Circle::new(middle, 30.0), color));
            });
        });
        let at = Pose::at(geometry::Point::new(80.3, 79.6));
        for size in [0.13, 0.4, 0.7, 1.0, 1.4] {
            for turn in [0.0, 0.3, 0.8, 1.6, 2.5] {
                let pose = at.turned(turn).sized(size);
                let [bar, _] = [&bar, &faded].map(|sprite| share(sprite, pose));
                if size > 0.9 && (turn == 0.8 || turn == 2.5) {
                    assert!(bar < 0.6, "a bar takes {bar} at {turn}");
                }
            }
        }
        assert_eq!(share(&bar, at), 1.0, "a box is as good for a bar that is upright");
    }
}
