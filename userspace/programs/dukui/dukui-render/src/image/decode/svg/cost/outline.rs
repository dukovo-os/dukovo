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
//! within one cell of the picture, so there are no more crossings than
//! pairs of edges in each cell. Those are few where many edges only lie
//! side by side, as in the chart of a long recording.

use resvg::tiny_skia::{Path, PathSegment, Point};

use super::{On, POINT, whole};

/// The rows that `tiny-skia` goes by within one of the picture.
const PARTS: f32 = 4.0;

/// The work of each of those rows that an edge goes by.
const ROW: u64 = 50;

/// The work of each pixel painted by itself, as an edge covers a part of it.
const PIXEL: u64 = 400;

/// The work of going again over two pixels of a row, for one of its edges.
const AGAIN: u64 = 3;

/// The work of two edges that change places.
const SWAP: u64 = 32;

/// The work of one step of this count, as it is done for each path before any
/// is drawn: an edge, or a cell that one goes through.
const STEP: u64 = 32;

/// The size of the cells that edges are counted in, in pixels. They are
/// narrow, as most edges of a long line chart go up and down.
const CELL_WIDTH: f32 = 2.0;
const CELL_HEIGHT: f32 = 8.0;

/// How long the pieces are that a curve is taken as, in pixels.
const PIECE: f32 = 8.0;

/// The most parts of a path that are all taken to cross one another, as it
/// would cost more to count them by cells.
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
    /// The cells that the path may touch, from the first of them, with how
    /// many edges are in each; none where the path has few parts.
    cells: Vec<u32>,
    /// For each of the rows of `PARTS` that the path may touch, and one more,
    /// how many edges begin less how many have ended; none where the path
    /// has few parts.
    begun: Vec<i64>,
    /// The first column of cells, the first row of them, and how many there
    /// are to a row.
    left: usize,
    top: usize,
    across: usize,
    /// How many straight edges there are.
    count: u32,
    /// How many rows of `PARTS` they go by, all together, and how many
    /// pixels.
    rows: u64,
    pixels: f64,
    /// The steps of the count so far.
    steps: u64,
}

impl Edges {
    /// None for a path that lies outside the layer.
    fn new(path: &Path, on: On) -> Option<Edges> {
        let place = path.bounds().transform(on.transform)?.round_out()?.intersect(&on.canvas)?;
        let place = place.to_rect();
        let (left, top) = (column(place.left()), row(place.top()));
        let across = column(place.right()) - left + 1;
        let down = row(place.bottom()) - top + 1;
        let (cells, begun) = if path.len() > FEW {
            (vec![0; across * down], vec![0; down * index(CELL_HEIGHT * PARTS) + 1])
        } else {
            (Vec::new(), Vec::new())
        };
        let (count, rows, pixels, steps) = (0, 0, 0.0, 0);
        Some(Edges { on, cells, begun, left, top, across, count, rows, pixels, steps })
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
        let pieces = (long / PIECE).ceil().clamp(1.0, PIECES);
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
        let (first_row, end_row) = (index((start * PARTS).round()), index((end * PARTS).round()));
        // An edge between the middles of two rows is left out, as is one
        // above or below the layer.
        if start >= end || first_row == end_row {
            return;
        }
        // What is beside the layer goes along its side.
        let slope = (below.x - above.x) / (below.y - above.y);
        let across_at = |y: f32| (above.x + (y - above.y) * slope).clamp(0.0, width);
        let (first, last) = (across_at(start), across_at(end));
        self.count = self.count.saturating_add(1);
        self.rows += (end_row - first_row) as u64;
        self.pixels += f64::from(end - start + (last - first).abs());
        if self.cells.is_empty() {
            return;
        }
        let begin = self.top * index(CELL_HEIGHT * PARTS);
        let most = self.begun.len() - 1;
        self.begun[first_row.saturating_sub(begin).min(most)] += 1;
        self.begun[end_row.saturating_sub(begin).min(most)] -= 1;
        if first.total_cmp(&last).is_eq() && (first <= 0.0 || first >= width) {
            return;
        }
        for row in row(start)..=row(end) {
            let row_top = row as f32 * CELL_HEIGHT;
            let one = across_at(start.max(row_top));
            let other = across_at(end.min(row_top + CELL_HEIGHT));
            for column in column(one.min(other))..=column(one.max(other)) {
                self.steps += 1;
                let row = row.saturating_sub(self.top) * self.across;
                let column = column.saturating_sub(self.left).min(self.across - 1);
                if let Some(edges) = self.cells.get_mut(row + column) {
                    *edges = edges.saturating_add(1);
                }
            }
        }
    }

    fn work(&self, touched: u64) -> u64 {
        let pairs = |edges: u32| u64::from(edges) * u64::from(edges) / 2;
        let crossings = if self.cells.is_empty() {
            pairs(self.count)
        } else {
            self.cells.iter().fold(0, |sum: u64, edges| sum.saturating_add(pairs(*edges)))
        };
        let width = u64::from(self.on.canvas.width());
        let mut edges = 0;
        let again = self.begun.iter().fold(0, |sum: u64, begun| {
            edges += begun;
            let edges = edges.unsigned_abs();
            sum.saturating_add(edges.saturating_mul(edges.min(width)))
        });
        let pixels = whole(self.pixels).min(touched).saturating_mul(PIXEL);
        self.rows
            .saturating_mul(ROW)
            .saturating_add(pixels)
            .saturating_add(crossings.saturating_mul(SWAP))
            .saturating_add(again.saturating_mul(AGAIN) / 2)
            .saturating_add((self.cells.len() + self.begun.len()) as u64)
            .saturating_add(self.steps.saturating_mul(STEP))
    }
}

/// The column of cells that is `at` pixels from the side of the layer.
fn column(at: f32) -> usize {
    index(at / CELL_WIDTH)
}

/// The row of cells that is `at` pixels from the top of the layer.
fn row(at: f32) -> usize {
    index(at / CELL_HEIGHT)
}

/// `number` as an index; the first for what is no number.
fn index(number: f32) -> usize {
    usize::try_from(whole(f64::from(number))).unwrap_or(usize::MAX)
}
