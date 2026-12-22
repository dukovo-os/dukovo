// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work of finding the pixels that a path covers, whatever they are
//! painted with.
//!
//! `tiny-skia` goes down the picture in quarter rows with a list of the
//! edges that each one meets, kept in order from left to right. So an edge
//! costs work in each row that it goes by, and again for each other edge
//! that it changes places with; and each pixel that an edge covers in part
//! is painted by itself. Between two edges within one pixel it also goes
//! over all that is already in the row, from its start.
//!
//! How many edges cross is not worked out one by one: two that cross do so
//! within one square of the picture, so there are no more crossings than
//! pairs of edges in each square. Those are few where many edges only lie
//! side by side, as in the chart of a long recording.

use resvg::tiny_skia::{Path, PathSegment, Point};

use super::{On, POINT, whole};

/// The work of each row an edge goes by.
const ROW: u64 = 200;

/// The work of each pixel painted by itself, as an edge covers a part of it.
const PIXEL: u64 = 400;

/// The work of each part of a row gone over again for an edge, in the
/// quarter rows of a square.
const AGAIN: u64 = 48;

/// The work of two edges that change places.
const SWAP: u64 = 32;

/// The work of one step of this count, as it is done for each path before any
/// is drawn: an edge, or a square that one goes through.
const STEP: u64 = 32;

/// The side of the squares that edges are counted in, in pixels.
const SQUARE: f32 = 8.0;

/// The most parts of a path that are all taken to cross one another, as it
/// would cost more to count them by squares.
const FEW: usize = 16;

/// The most straight pieces that a curve is taken as.
const PIECES: f32 = 64.0;

/// The work of finding the pixels of `path` where it is drawn as `on` has
/// it, of which it touches at most `touched`.
pub(super) fn work(path: &Path, on: On, touched: u64) -> u64 {
    let points = (path.points().len() as u64).saturating_mul(POINT);
    let Some(mut edges) = Edges::new(path, on) else { return points };
    // Each part of a path is closed to be filled.
    let mut first = Point::zero();
    let mut last = Point::zero();
    for segment in path.segments() {
        let from = last;
        match segment {
            PathSegment::MoveTo(point) => {
                edges.line(last, first);
                (first, last) = (point, point);
            }
            PathSegment::LineTo(point) => {
                edges.line(from, point);
                last = point;
            }
            PathSegment::QuadTo(turn, point) => {
                edges.curve([from, turn, turn, point]);
                last = point;
            }
            PathSegment::CubicTo(turn, other, point) => {
                edges.curve([from, turn, other, point]);
                last = point;
            }
            PathSegment::Close => {
                edges.line(last, first);
                last = first;
            }
        }
    }
    edges.line(last, first);
    edges.work(touched).saturating_add(points)
}

/// How long `path` is where it is drawn as `on` has it, in pixels, each way
/// between two of its points no longer than across the layer, as the rest
/// is cut.
pub(super) fn length(path: &Path, on: On) -> f64 {
    let across = f64::from(on.canvas.width()) + f64::from(on.canvas.height());
    ways(path, |way| (way * f64::from(on.scale())).min(across))
}

/// The sum of what `measure` makes of how far it is from each point of
/// `path` to the next, before it is placed. A curve is no longer than the
/// way along its control points.
pub(super) fn ways(path: &Path, measure: impl Fn(f64) -> f64) -> f64 {
    parts(path).flatten().map(measure).sum()
}

/// How long the longest curve of `path` is at the most, before it is placed;
/// 0 where it has none.
pub(super) fn longest_curve(path: &Path) -> f64 {
    // The points of a straight part after its first are all its end.
    parts(path).filter(|part| part[1] > 0.0).map(|part| part.iter().sum()).fold(0.0, f64::max)
}

/// How far it is from each point of a part of `path` to the next, for each
/// of its parts; 0 for the ways that a part does not have.
fn parts(path: &Path) -> impl Iterator<Item = [f64; 3]> + '_ {
    let mut first = Point::zero();
    let mut last = Point::zero();
    path.segments().map(move |segment| {
        let next = match segment {
            PathSegment::MoveTo(point) => {
                (first, last) = (point, point);
                [point; 3]
            }
            PathSegment::LineTo(point) => [point; 3],
            PathSegment::QuadTo(turn, point) => [turn, point, point],
            PathSegment::CubicTo(turn, other, point) => [turn, other, point],
            PathSegment::Close => [first; 3],
        };
        next.map(|point| f64::from(std::mem::replace(&mut last, point).distance(point)))
    })
}

/// The edges of a path within a layer.
struct Edges {
    on: On,
    /// The squares that the path may touch, from the first of them, with how
    /// many edges are in each; none where the path has few parts.
    squares: Vec<u32>,
    /// The column and the row of the first square, and how many there are to
    /// a row.
    left: usize,
    top: usize,
    across: usize,
    /// How many straight edges there are.
    count: u32,
    /// How many rows they go by, all together, and how many pixels.
    rows: f64,
    pixels: f64,
    /// The steps of the count so far.
    steps: u64,
}

impl Edges {
    /// None for a path that lies outside the layer.
    fn new(path: &Path, on: On) -> Option<Edges> {
        let place = path.bounds().transform(on.transform)?.round_out()?.intersect(&on.canvas)?;
        let place = place.to_rect();
        let (left, top) = (square(place.left()), square(place.top()));
        let across = square(place.right()) - left + 1;
        let down = square(place.bottom()) - top + 1;
        let squares = if path.len() > FEW { vec![0; across * down] } else { Vec::new() };
        Some(Edges { on, squares, left, top, across, count: 0, rows: 0.0, pixels: 0.0, steps: 0 })
    }

    fn line(&mut self, from: Point, to: Point) {
        let (mut from, mut to) = (from, to);
        self.on.transform.map_point(&mut from);
        self.on.transform.map_point(&mut to);
        self.placed(from, to);
    }

    /// The curve from the first of `points` to the last, by those between.
    fn curve(&mut self, mut points: [Point; 4]) {
        self.on.transform.map_points(&mut points);
        let long: f32 = points.windows(2).map(|two| two[0].distance(two[1])).sum();
        let pieces = (long / SQUARE).ceil().clamp(1.0, PIECES);
        let between = |from: Point, to: Point, at: f32| {
            Point::from_xy(from.x + (to.x - from.x) * at, from.y + (to.y - from.y) * at)
        };
        let [first, turn, other, end] = points;
        let mut last = first;
        let mut piece = 0.0;
        while piece < pieces {
            piece += 1.0;
            let at = piece / pieces;
            let middle = between(turn, other, at);
            let before = between(between(first, turn, at), middle, at);
            let after = between(middle, between(other, end, at), at);
            let next = between(before, after, at);
            self.placed(last, next);
            last = next;
        }
    }

    /// An edge between two points of the layer.
    fn placed(&mut self, from: Point, to: Point) {
        self.steps += 1;
        let (above, below) = if from.y <= to.y { (from, to) } else { (to, from) };
        let (width, height) = (self.on.canvas.width() as f32, self.on.canvas.height() as f32);
        let (start, end) = (above.y.max(0.0), below.y.min(height));
        // A level edge, or one that is above or below the layer, is left out.
        if start >= end {
            return;
        }
        // What is beside the layer goes along its side.
        let slope = (below.x - above.x) / (below.y - above.y);
        let across_at = |y: f32| (above.x + (y - above.y) * slope).clamp(0.0, width);
        let (first, last) = (across_at(start), across_at(end));
        self.count = self.count.saturating_add(1);
        self.rows += f64::from(end - start);
        self.pixels += f64::from(end - start + (last - first).abs());
        let beside = first.total_cmp(&last).is_eq() && (first <= 0.0 || first >= width);
        if self.squares.is_empty() || beside {
            return;
        }
        for row in square(start)..=square(end) {
            let row_top = row as f32 * SQUARE;
            let one = across_at(start.max(row_top));
            let other = across_at(end.min(row_top + SQUARE));
            for column in square(one.min(other))..=square(one.max(other)) {
                self.steps += 1;
                let row = row.saturating_sub(self.top) * self.across;
                let column = column.saturating_sub(self.left).min(self.across - 1);
                if let Some(edges) = self.squares.get_mut(row + column) {
                    *edges = edges.saturating_add(1);
                }
            }
        }
    }

    fn work(&self, touched: u64) -> u64 {
        let pairs = |edges: u32| u64::from(edges) * u64::from(edges) / 2;
        let crossings = if self.squares.is_empty() {
            pairs(self.count)
        } else {
            self.squares.iter().fold(0, |sum: u64, edges| sum.saturating_add(pairs(*edges)))
        };
        let again = self.squares.chunks(self.across).fold(0, |sum: u64, row| {
            let edges = row.iter().map(|&edges| u64::from(edges)).sum::<u64>();
            sum.saturating_add(
                edges.saturating_mul(edges.min(whole(f64::from(SQUARE) * self.across as f64))),
            )
        });
        let rows = whole(self.rows).saturating_mul(ROW);
        let pixels = whole(self.pixels).min(touched).saturating_mul(PIXEL);
        rows.saturating_add(pixels)
            .saturating_add(crossings.saturating_mul(SWAP))
            .saturating_add(again.saturating_mul(AGAIN))
            .saturating_add(self.squares.len() as u64)
            .saturating_add(self.steps.saturating_mul(STEP))
    }
}

/// The square that is `at` pixels from the side of the layer.
fn square(at: f32) -> usize {
    usize::try_from(whole(f64::from(at / SQUARE))).unwrap_or(usize::MAX)
}
