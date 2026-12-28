// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Draws a [`Plan`]: the lines of the axes, the marks in the colors, shapes
//! and dashes of their series, and what the person points at or chose.
//!
//! Every length here is in logical pixels from the chart's top left corner.

use dukui_render::color::Color;
use dukui_render::geometry::{
    Circle, Line, Path, Point, Rect, RoundedRect, Shape as Shaped, Size, Vector,
};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_tokens::Token;

use super::mark::{Curve, Shape};
use super::model::{Model, Series, Slice};
use super::plan::{CHIP, Entry, Label, Plan, Ring, SHADES, Sample, Worded};
use super::reduce::{Block, CELL, Dot, Drawn};
use crate::controls::look::data_color;
use crate::render::Painter;
use crate::widget::{Direction, PaintCx};

/// How thick a series' line is, and in high contrast.
const LINE: f64 = 2.0;
const LINE_HIGH: f64 = 2.5;

/// How much of an area's color covers the ground.
const AREA: f32 = 0.24;
/// The same for one that stands on another, which its own line parts.
const AREA_STACKED: f32 = 0.55;

/// The radius of a point's shape, and of the corners of a bar and a square.
pub(super) const POINT: f64 = 4.5;
const BAR_CORNER: f64 = 4.0;
const SQUARE_CORNER: f64 = 3.0;

/// The part of its place that a bar, or the bars side by side there, fill.
const BAR_PART: f64 = 0.62;
/// The widest a bar is.
const BAR_MOST: f64 = 64.0;

/// How much of the data the ground under words that lie over it covers.
const WORDS_GROUND: f32 = 0.85;

/// The room between two parts of a bar, two squares and two slices.
const PART_GAP: f64 = 2.0;

/// How many colors high contrast has for the series; how thick a line of
/// its hatching is, and how far from the next.
const HIGH_COLORS: usize = 3;
const HATCH: f64 = 1.5;
const HATCH_APART: f64 = 6.0;

/// The dashes of a line, by the series' number: solid, dashed, dotted, and
/// both in turn.
const DASHES: [&[f64]; 4] = [&[], &[8.0, 4.0], &[2.0, 3.0], &[9.0, 3.0, 2.0, 3.0]];

/// A turn from the top, clockwise, as the angle of a point.
fn around(ring: Ring, radius: f64, turn: f64) -> Point {
    let angle = std::f64::consts::TAU * turn - std::f64::consts::FRAC_PI_2;
    ring.center + Vector::new(radius * angle.cos(), radius * angle.sin())
}

/// What draws a chart.
pub(super) struct Drawing<'a, 'b> {
    pub(super) cx: &'a PaintCx<'b>,
    pub(super) plan: &'a Plan,
    pub(super) model: &'a Model,
    /// Each series cut to the plot, and the model they are of: an earlier
    /// one until the pool has cut this.
    pub(super) drawn: &'a [Drawn],
    pub(super) drawn_of: &'a Model,
    /// The slices of the model, or where they are on the way to theirs.
    pub(super) slices: &'a [Slice],
    /// The place along that the pointer or the keys are at, or the item: its
    /// series and its step.
    pub(super) at: Option<f64>,
    pub(super) item: Option<(usize, usize)>,
    /// The span along that is chosen.
    pub(super) span: Option<(f64, f64)>,
    /// The slice that the pointer or the keys are at.
    pub(super) slice: Option<usize>,
    /// Whether every series is gray, as in the strip of the whole data.
    pub(super) gray: bool,
}

/// The field that a sunken chart lies in.
pub(super) fn paint_field(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    let radius = cx.token_size("corner.field");
    painter.fill(&RoundedRect::new(bounds, radius), cx.color(Token::Sunken));
    let edge = RoundedRect::new(bounds.inset(0.5), radius);
    painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
}

/// The color of the series numbered `number`, or of all the others.
pub(super) fn series_token(number: Option<usize>) -> Token {
    match number {
        // Within 1 to 8, so the cast keeps it.
        Some(number) => Token::Series(((number.max(1) - 1) % usize::from(Token::SERIES)) as u8 + 1),
        None => Token::Muted,
    }
}

/// The dash of the series numbered `number`: the ninth has the first's
/// color and shape with the next dash.
fn dash(number: Option<usize>) -> &'static [f64] {
    let before = number.unwrap_or(1).max(1) - 1;
    DASHES[(before + before / usize::from(Token::SERIES)) % DASHES.len()]
}

impl Drawing<'_, '_> {
    fn color(&self, series: &Series) -> Color {
        if self.gray {
            return self.cx.color(Token::Muted).with_alpha(0.7);
        }
        self.cx.color(series.token.unwrap_or_else(|| series_token(series.number)))
    }

    fn line_style(&self, number: Option<usize>) -> StrokeStyle {
        if self.gray {
            return StrokeStyle::new(1.0).join(Join::Round);
        }
        let width = if self.cx.high_contrast() { LINE_HIGH } else { LINE };
        StrokeStyle::new(width).join(Join::Round).dashes(dash(number))
    }

    /// A color of the person's data, or the series' own.
    fn item_color(&self, series: &Series, step: usize) -> Color {
        if self.gray {
            return self.color(series);
        }
        let item = series.item(step);
        if let Some(color) = series.colors.as_ref().and_then(|colors| colors.get(item)) {
            let ground = self.cx.color(Token::Background);
            return data_color(color.in_scheme(self.cx.inherited.tokens), ground);
        }
        if let (Some(shades), Some((least, most))) = (&series.shades, self.drawn_of.shades) {
            let amount = shades.0[item];
            if amount.is_nan() {
                return self.shade(0.0);
            }
            let part = if most > least { (amount - least) / (most - least) } else { 1.0 };
            return self.shade(part as f32);
        }
        self.color(series)
    }

    /// Fills `shape`, which lies within `within`, in `color`: that of the
    /// series numbered `number`. High contrast has only three colors, so the
    /// fourth series on is hatched there, and the seventh on both ways.
    fn fill(
        &self,
        painter: &mut Painter<'_>,
        shape: &impl Shaped,
        within: Rect,
        color: Color,
        number: Option<usize>,
    ) {
        painter.fill(shape, color);
        let ways = number.map_or(0, |number| (number.max(1) - 1) / HIGH_COLORS % 3);
        if ways == 0 || !self.cx.high_contrast() {
            return;
        }
        let ground = self.cx.color(Token::Background);
        let style = StrokeStyle::new(HATCH);
        let tall = within.height();
        let lines = ((within.width() + tall) / HATCH_APART).ceil().max(0.0) as usize;
        painter.clip(shape, |painter| {
            for line in 0..lines {
                let x = within.left() + line as f64 * HATCH_APART;
                let (top, bottom) = (within.top(), within.bottom());
                let down = Line::new(Point::new(x, top), Point::new(x - tall, bottom));
                painter.stroke(&down, ground, &style);
                if ways == 2 {
                    let up = Line::new(Point::new(x, bottom), Point::new(x - tall, top));
                    painter.stroke(&up, ground, &style);
                }
            }
        });
    }

    /// The shade for `part` of the greatest amount: from the ground toward
    /// the first series' color, and past it toward the text's, so that it
    /// goes one way in every scheme.
    fn shade(&self, part: f32) -> Color {
        let (ground, ink) = (self.cx.color(Token::Border), self.cx.color(Token::Series(1)));
        if self.cx.high_contrast() {
            // The border, the first series and the text are one color there.
            return Color::mix(self.cx.color(Token::Background), ink, 0.2 + 0.8 * part);
        }
        if part < 0.7 {
            return Color::mix(ground, ink, part / 0.7);
        }
        Color::mix(ink, self.cx.color(Token::Text), (part - 0.7) / 0.3 * 0.45)
    }

    pub(super) fn paint(&self, painter: &mut Painter<'_>) {
        self.paint_grid(painter);
        if let Some(ring) = self.plan.ring {
            for (index, slice) in self.slices.iter().enumerate() {
                self.paint_slice(painter, ring, slice, self.slice == Some(index));
            }
        }
        // A line at the edge of the plot is as thick as one within.
        let mut room = self.plan.plot.outset(POINT + 1.0);
        if self.plan.along != self.plan.whole {
            // What lies beside the part that shows is cut off at its edge.
            let plot = self.plan.plot;
            if self.plan.flat {
                (room.origin.y, room.size.height) = (plot.top(), plot.height());
            } else {
                (room.origin.x, room.size.width) = (plot.left(), plot.width());
            }
        }
        painter.clip(&room, |painter| {
            self.paint_rules(painter, true);
            self.paint_span(painter);
            self.paint_marks(painter);
            self.paint_rules(painter, false);
            self.paint_at(painter);
        });
        self.paint_words(painter);
        for entry in &self.plan.legend {
            self.paint_entry(painter, entry);
        }
    }

    fn paint_marks(&self, painter: &mut Painter<'_>) {
        for (index, (series, drawn)) in self.drawn_of.series.iter().zip(self.drawn).enumerate() {
            match drawn {
                Drawn::Runs(runs) => self.paint_runs(painter, series, runs),
                Drawn::Blocks(blocks) => self.paint_blocks(painter, index, series, blocks),
                Drawn::Density(cells, columns, most) => {
                    self.paint_density(painter, series, cells, *columns, *most);
                }
            }
        }
    }

    /// The whole data in gray, with `frame` about what shows above.
    pub(super) fn paint_strip(&self, painter: &mut Painter<'_>, frame: Option<Rect>) {
        painter.clip(&self.plan.plot.outset(1.0), |painter| self.paint_marks(painter));
        let Some(frame) = frame else { return };
        let ink = self.cx.color(Token::Warn);
        painter.fill(&frame, ink.with_alpha(0.12));
        painter.stroke(&RoundedRect::new(frame, 3.0), ink, &StrokeStyle::new(1.5));
        let tall = frame.height() * 0.45;
        for x in [frame.left(), frame.right()] {
            let at = Point::new(x - 2.5, frame.center().y - tall / 2.0);
            painter.fill(&RoundedRect::new(Rect::new(at, Size::new(5.0, tall)), 2.5), ink);
        }
    }

    fn paint_grid(&self, painter: &mut Painter<'_>) {
        let plot = self.plan.plot;
        let mut ink = self.cx.color(Token::Border);
        if self.cx.high_contrast() {
            // The border is as bright as the first series there.
            ink = Color::mix(self.cx.color(Token::Background), ink, 0.45);
        }
        for y in &self.plan.across {
            let line = Rect::new(Point::new(plot.left(), y.round()), Size::new(plot.width(), 1.0));
            painter.fill(&line, ink);
        }
        for x in &self.plan.downward {
            let line = Rect::new(Point::new(x.round(), plot.top()), Size::new(1.0, plot.height()));
            painter.fill(&line, ink);
        }
    }

    fn label(&self, painter: &mut Painter<'_>, label: &Label, ink: Token) {
        label.laid.paint(painter, label.at, self.cx.color(ink), Antialias::Gray);
    }

    fn paint_words(&self, painter: &mut Painter<'_>) {
        for label in &self.plan.labels {
            self.label(painter, label, Token::Muted);
        }
        for label in &self.plan.annotations {
            self.label(painter, label, Token::Text);
        }
        for (rule, label) in self.model.rules.iter().zip(&self.plan.rules) {
            let Some(Worded { label, covers }) = label else { continue };
            if *covers {
                let ground = Rect::new(label.at, label.laid.size()).outset(2.0);
                let ink = self.cx.color(Token::Background).with_alpha(WORDS_GROUND);
                painter.fill(&RoundedRect::new(ground, SQUARE_CORNER), ink);
            }
            let ink = if rule.end.is_some() { Token::Muted } else { Token::Warn };
            self.label(painter, label, rule.token.unwrap_or(ink));
        }
        for (index, label) in self.plan.center.iter().enumerate() {
            self.label(painter, label, if index == 0 { Token::Text } else { Token::Muted });
        }
    }

    /// The shaded spans, or the lines, which lie over the marks.
    fn paint_rules(&self, painter: &mut Painter<'_>, spans: bool) {
        let plot = self.plan.plot;
        for rule in self.model.rules.iter().filter(|rule| rule.end.is_some() == spans) {
            let along = rule.across != self.plan.flat;
            let place = |value: f64| {
                if along {
                    self.plan.point(value, self.plan.up.low, false)
                } else {
                    self.plan.point(self.plan.along.low, value, rule.on_end)
                }
            };
            let (from, to) = (place(rule.at), place(rule.end.unwrap_or(rule.at)));
            if let Some(token) = rule.end.map(|_| rule.token) {
                let (one, other) = if rule.across {
                    (Point::new(from.x, plot.top()), Point::new(to.x, plot.bottom()))
                } else {
                    (Point::new(plot.left(), from.y), Point::new(plot.right(), to.y))
                };
                let Some(area) = Rect::from_points(one, other).intersect(&plot) else { continue };
                let ink = self.cx.color(token.unwrap_or(Token::Muted)).with_alpha(0.13);
                painter.fill(&area, ink);
                continue;
            }
            let (one, other) = if rule.across {
                (Point::new(from.x, plot.top()), Point::new(from.x, plot.bottom()))
            } else {
                (Point::new(plot.left(), from.y), Point::new(plot.right(), from.y))
            };
            let ink = self.cx.color(rule.token.unwrap_or(Token::Warn));
            painter.stroke(&Line::new(one, other), ink, &StrokeStyle::new(1.5).dashes(&[6.0, 4.0]));
        }
    }

    /// The edge of a run at its high values, or its low ones: added to
    /// `path`, which goes on to it where it has begun.
    fn edge(&self, path: &mut Path, series: &Series, run: &[Dot], low: bool, begun: bool) {
        let at = |dot: &Dot| {
            self.plan.point(dot.along, if low { dot.low } else { dot.high }, series.on_end)
        };
        let points: Vec<Point> =
            if low { run.iter().rev().map(at).collect() } else { run.iter().map(at).collect() };
        let points: Vec<Point> =
            points.into_iter().filter(|point| point.x.is_finite() && point.y.is_finite()).collect();
        let Some((first, rest)) = points.split_first() else { return };
        if begun {
            path.line_to(*first);
        } else {
            path.move_to(*first);
        }
        match series.curve {
            Curve::Linear => rest.iter().for_each(|point| path.line_to(*point)),
            Curve::Step => {
                let mut before = *first;
                for point in rest {
                    // A level holds until the next item, whichever way the
                    // edge is gone along.
                    let corner = if low {
                        Point::new(before.x, point.y)
                    } else {
                        Point::new(point.x, before.y)
                    };
                    path.line_to(corner);
                    path.line_to(*point);
                    before = *point;
                }
            }
            Curve::Monotone => monotone(path, &points),
        }
    }

    fn paint_runs(&self, painter: &mut Painter<'_>, series: &Series, runs: &[Vec<Dot>]) {
        let ink = self.color(series);
        let style = self.line_style(series.number);
        for run in runs {
            if series.shape == Shape::Area {
                let mut area = Path::new();
                self.edge(&mut area, series, run, false, false);
                self.edge(&mut area, series, run, true, true);
                area.close();
                let over = if series.stands() { AREA_STACKED } else { AREA };
                painter.fill(&area, ink.with_alpha(over));
            }
            if let [only] = run.as_slice() {
                // One reading between two gaps has no line, but is there.
                let at = self.plan.point(only.along, only.high, series.on_end);
                painter.fill(&Circle::new(at, LINE), ink);
                continue;
            }
            let mut line = Path::new();
            self.edge(&mut line, series, run, false, false);
            painter.stroke(&line, ink, &style);
        }
    }

    /// The rectangle of a bar or a square.
    fn block(&self, series: &Series, block: &Block) -> Rect {
        let plan = self.plan;
        let up = if series.on_end { &plan.up_end } else { &plan.up };
        // A bar on a scale by powers has no zero to stand on.
        let low = if up.log { block.low.max(up.low) } else { block.low };
        let (one, other) = (
            plan.point(block.along, low, series.on_end),
            plan.point(block.end, block.high, series.on_end),
        );
        let spans = Rect::from_points(one, other);
        let place = plan.wide(self.drawn_of.step);
        if series.shape == Shape::Rect {
            let rect = plan.square(series.on_end, block, self.drawn_of.step);
            let gap = if rect.width().min(rect.height()) > 4.0 * PART_GAP { PART_GAP } else { 0.0 };
            return rect.inset(gap / 2.0);
        }
        let grown = |rect: Rect, wide: f64, shift: f64| {
            if plan.flat {
                let origin = Point::new(rect.left(), rect.center().y - wide / 2.0 + shift);
                Rect::new(origin, Size::new(rect.width(), wide))
            } else {
                let origin = Point::new(rect.center().x - wide / 2.0 + shift, rect.top());
                Rect::new(origin, Size::new(wide, rect.height()))
            }
        };
        if block.end != block.along {
            return spans;
        }
        let (slot, slots) = series.slot;
        let all = (place * BAR_PART).min(BAR_MOST * slots as f64);
        let wide = all / slots as f64;
        let shift = (slot as f64 + 0.5) * wide - all / 2.0;
        let gap = if slots > 1 && wide > 4.0 * PART_GAP { PART_GAP } else { 0.0 };
        grown(spans, (wide - gap).max(1.0 / self.cx.scale()), shift)
    }

    fn paint_blocks(
        &self,
        painter: &mut Painter<'_>,
        index: usize,
        series: &Series,
        blocks: &[Block],
    ) {
        // A bar far beyond a scale that the app set ends beside the plot.
        let room = self.plan.plot.outset(2.0 * BAR_CORNER);
        for block in blocks {
            let ink = self.item_color(series, block.step);
            let lit = self.at == Some(block.along) || self.item == Some((index, block.step));
            if series.shape == Shape::Point {
                let at = self.plan.point(block.along, block.high, series.on_end);
                if !room.contains(at) {
                    continue;
                }
                let radius = self.radius(series, block.step);
                shape(painter, series.number, at, if lit { radius + 1.5 } else { radius }, ink);
                continue;
            }
            let rect = self.block(series, block);
            // What has no place on a scale by powers is not a rectangle.
            let sides = [rect.left(), rect.top(), rect.width(), rect.height()];
            let rect = rect.intersect(&room).filter(|_| sides.iter().all(|side| side.is_finite()));
            let Some(mut rect) = rect else { continue };
            if series.shape == Shape::Rect {
                painter.fill(&RoundedRect::new(rect, SQUARE_CORNER), ink);
                if lit {
                    let ring = RoundedRect::new(rect.inset(0.75), SQUARE_CORNER);
                    painter.stroke(&ring, self.cx.color(Token::Text), &StrokeStyle::new(1.5));
                }
                continue;
            }
            let ink = if lit { Color::mix(ink, self.cx.color(Token::Text), 0.4) } else { ink };
            let last = !series.stands() || self.is_top(index, block.along, block.high >= block.low);
            if series.stands() && !last {
                // The parts of a bar are apart from one another.
                let along = if self.plan.flat { rect.width() } else { rect.height() };
                if along > 2.0 * PART_GAP {
                    if self.plan.flat {
                        rect.size.width -= PART_GAP;
                    } else {
                        rect.origin.y += PART_GAP;
                        rect.size.height -= PART_GAP;
                    }
                }
            }
            let radius = if last { BAR_CORNER } else { 0.0 };
            let shape = bar(rect, radius, self.plan.flat, block.high >= block.low);
            let own = series.token.is_none() && series.colors.is_none() && !self.gray;
            self.fill(painter, &shape, rect, ink, series.number.filter(|_| own));
        }
    }

    /// Whether no series stands on the one at `index` at `along`.
    fn is_top(&self, index: usize, along: f64, over: bool) -> bool {
        let all = &self.drawn_of.series;
        !all[index + 1..].iter().any(|series| {
            series.stands()
                && series.shape == all[index].shape
                && series.at(along).is_some_and(|step| {
                    let value = series.value(step);
                    if over { value > 0.0 } else { value < 0.0 }
                })
        })
    }

    /// The radius of a point: by the square root of its amount, so that its
    /// area says how much it is.
    fn radius(&self, series: &Series, step: usize) -> f64 {
        match &series.sizes {
            Some(sizes) if self.drawn_of.largest > 0.0 => {
                let part = (sizes.0[series.item(step)].max(0.0) / self.drawn_of.largest).sqrt();
                let most = (self.plan.plot.height() / 9.0).clamp(POINT, 26.0);
                (most * if part.is_nan() { 0.0 } else { part }).max(2.0)
            }
            _ => POINT,
        }
    }

    fn paint_density(
        &self,
        painter: &mut Painter<'_>,
        series: &Series,
        cells: &[u32],
        columns: usize,
        most: u32,
    ) {
        let ink = self.color(series);
        let plot = self.plan.plot;
        for (index, count) in cells.iter().enumerate().filter(|(_, count)| **count > 0) {
            let (column, row) = (index % columns, index / columns);
            let at = Point::new(
                plot.left() + column as f64 * CELL,
                plot.bottom() - (row + 1) as f64 * CELL,
            );
            // By the root, so that a cell of one point shows beside one of
            // thousands.
            let part = (f64::from(*count) / f64::from(most.max(1))).sqrt() as f32;
            let cell = Rect::new(at, Size::new(CELL, CELL));
            painter.fill(&cell, ink.with_alpha(0.25 + 0.75 * part));
        }
    }

    /// The span that is chosen.
    fn paint_span(&self, painter: &mut Painter<'_>) {
        let Some((from, to)) = self.span else { return };
        let plot = self.plan.plot;
        let half = if self.plan.along.width() > 0.0 && self.has_blocks() {
            self.model.step / 2.0
        } else {
            0.0
        };
        let one = self.plan.point(from.min(to) - half, self.plan.up.low, false);
        let other = self.plan.point(from.max(to) + half, self.plan.up.low, false);
        let area = if self.plan.flat {
            Rect::from_points(Point::new(plot.left(), one.y), Point::new(plot.right(), other.y))
        } else {
            Rect::from_points(Point::new(one.x, plot.top()), Point::new(other.x, plot.bottom()))
        };
        if let Some(area) = area.intersect(&plot) {
            painter.fill(&area, self.cx.color(Token::Accent).with_alpha(0.22));
        }
    }

    fn has_blocks(&self) -> bool {
        self.model.series.iter().any(|series| matches!(series.shape, Shape::Bar | Shape::Rect))
    }

    /// The line at the place that is pointed at or chosen, and the points of
    /// the series there. Bars and squares are lit instead.
    fn paint_at(&self, painter: &mut Painter<'_>) {
        let Some(at) = self.at else { return };
        if self.has_blocks() || !self.plan.along.contains(at) {
            return;
        }
        let plot = self.plan.plot;
        let place = self.plan.point(at, self.plan.up.low, false);
        let line =
            Rect::new(Point::new(place.x.round(), plot.top()), Size::new(1.0, plot.height()));
        painter.fill(&line, self.cx.color(Token::Text).with_alpha(0.75));
        for series in self.model.series.iter().filter(|series| series.shape != Shape::Point) {
            let Some(step) = series.at(at).filter(|step| series.reads(*step)) else { continue };
            let point = self.plan.point(at, series.low_high(step).1, series.on_end);
            let ink = self.color(series);
            // A ring of the ground parts the point from its line.
            painter.fill(&Circle::new(point, POINT + 2.0), self.cx.color(Token::Background));
            shape(painter, series.number, point, POINT, ink);
        }
    }

    fn paint_slice(&self, painter: &mut Painter<'_>, ring: Ring, slice: &Slice, lit: bool) {
        let levels = self.model.slices.iter().map(|slice| slice.level).max().unwrap_or(0) + 1;
        let hole = ring.radius * self.model.inner;
        let band = (ring.radius - hole) / levels as f64;
        let inner = hole + band * slice.level as f64;
        let outer = inner + band - if slice.level + 1 < levels { 1.0 } else { 0.0 };
        let color = match slice.color {
            Some(color) => data_color(
                color.in_scheme(self.cx.inherited.tokens),
                self.cx.color(Token::Background),
            ),
            None => self.cx.color(series_token(slice.number)),
        };
        // What lies further out is paler, of its folder's color.
        let color = Color::mix(color, self.cx.color(Token::Text), 0.18 * slice.level.min(3) as f32);
        let color = if lit { Color::mix(color, self.cx.color(Token::Text), 0.3) } else { color };
        let sweep = self.mirrored(slice);
        let side = 2.0 * outer;
        let within = Rect::new(ring.center - Vector::new(outer, outer), Size::new(side, side));
        let number = if slice.color.is_some() { None } else { slice.number };
        self.fill(painter, &sector(ring, (inner, outer), sweep), within, color, number);
    }

    /// Where a slice begins and ends, of a whole turn: they go round the
    /// other way in a language that reads from the right.
    fn mirrored(&self, slice: &Slice) -> (f64, f64) {
        let (from, to) = (slice.start, slice.start + slice.sweep);
        match self.cx.direction() {
            Direction::LeftToRight => (from, to),
            Direction::RightToLeft => (1.0 - to, 1.0 - from),
        }
    }

    fn paint_entry(&self, painter: &mut Painter<'_>, entry: &Entry) {
        let place = entry.place;
        match entry.sample {
            Sample::More => {}
            Sample::Series(index) => {
                let series = &self.model.series[index];
                self.sample(painter, series, place);
            }
            Sample::Slice(index) => {
                let slice = &self.model.slices[index];
                let color = match slice.color {
                    Some(color) => data_color(
                        color.in_scheme(self.cx.inherited.tokens),
                        self.cx.color(Token::Background),
                    ),
                    None => self.cx.color(series_token(slice.number)),
                };
                let number = if slice.color.is_some() { None } else { slice.number };
                self.fill(painter, &chip(place), place, color, number);
            }
            Sample::Shades => {
                for index in 0..SHADES {
                    let at = Point::new(place.left() + index as f64 * (CHIP + 2.0), place.top());
                    let cell = Rect::new(at, Size::new(CHIP, place.height()));
                    let mirrored = self.cx.direction() == Direction::RightToLeft;
                    let index = if mirrored { SHADES - 1 - index } else { index };
                    let part = index as f32 / (SHADES - 1) as f32;
                    painter.fill(&chip(cell), self.shade(part));
                }
            }
        }
        self.label(painter, &entry.name, Token::Muted);
        if let Some(value) = &entry.value {
            let shades = matches!(entry.sample, Sample::Shades);
            self.label(painter, value, if shades { Token::Muted } else { Token::Text });
        }
    }

    /// The sample of a series in the legend: its shape for points, and its
    /// line for all else.
    fn sample(&self, painter: &mut Painter<'_>, series: &Series, place: Rect) {
        let ink = self.color(series);
        if series.shape == Shape::Point {
            shape(painter, series.number, place.center(), POINT, ink);
            return;
        }
        let y = place.center().y;
        let line = Line::new(Point::new(place.left(), y), Point::new(place.right(), y));
        let style = match series.shape {
            Shape::Line | Shape::Area => self.line_style(series.number),
            _ => StrokeStyle::new(3.0),
        };
        painter.stroke(&line, ink, &style);
    }
}

/// A chip of a color in the middle of `place`.
pub(super) fn chip(place: Rect) -> RoundedRect {
    let top = place.top() + ((place.height() - CHIP) / 2.0).round();
    let square = Rect::new(Point::new(place.left(), top), Size::new(CHIP, CHIP));
    RoundedRect::new(square, 2.5)
}

/// The shape of the series numbered `number`, about `at`: circle, triangle,
/// square, diamond, triangle down, ring, cross and plus.
pub(super) fn shape(
    painter: &mut Painter<'_>,
    number: Option<usize>,
    at: Point,
    radius: f64,
    ink: Color,
) {
    let corners = |points: &[(f64, f64)]| {
        let mut path = Path::new();
        for (index, (x, y)) in points.iter().enumerate() {
            let point = at + Vector::new(x * radius, y * radius);
            if index == 0 { path.move_to(point) } else { path.line_to(point) }
        }
        path.close();
        path
    };
    let mut crossed = |turn: f64| {
        let style = StrokeStyle::new(radius * 0.62).cap(Cap::Butt);
        for turn in [turn, turn + std::f64::consts::FRAC_PI_2] {
            let arm = Vector::new(turn.cos(), turn.sin()) * (radius * 1.1);
            painter.stroke(&Line::new(at - arm, at + arm), ink, &style);
        }
    };
    match (number.unwrap_or(1).max(1) - 1) % usize::from(Token::SERIES) {
        0 => painter.fill(&Circle::new(at, radius), ink),
        1 => painter.fill(&corners(&[(0.0, -1.15), (1.1, 0.85), (-1.1, 0.85)]), ink),
        2 => painter.fill(&corners(&[(-0.9, -0.9), (0.9, -0.9), (0.9, 0.9), (-0.9, 0.9)]), ink),
        3 => painter.fill(&corners(&[(0.0, -1.25), (1.25, 0.0), (0.0, 1.25), (-1.25, 0.0)]), ink),
        4 => painter.fill(&corners(&[(0.0, 1.15), (1.1, -0.85), (-1.1, -0.85)]), ink),
        5 => {
            let style = StrokeStyle::new(radius * 0.5);
            painter.stroke(&Circle::new(at, radius * 0.8), ink, &style);
        }
        6 => crossed(std::f64::consts::FRAC_PI_4),
        _ => crossed(0.0),
    }
}

/// A bar in `rect`, round at the end that is away from zero.
fn bar(rect: Rect, radius: f64, flat: bool, over: bool) -> Path {
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    // The corners in turn from the top left, and which of them are round.
    let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
    let round = match (flat, over) {
        (false, true) => [true, true, false, false],
        (false, false) => [false, false, true, true],
        (true, true) => [false, true, true, false],
        (true, false) => [true, false, false, true],
    };
    // The way from each corner to the next.
    let ways = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
    let mut path = Path::new();
    for index in 0..4 {
        let corner = Point::new(corners[index].0, corners[index].1);
        let cut = if round[index] { radius } else { 0.0 };
        let (before, after) = (ways[(index + 3) % 4], ways[index]);
        let from = corner - Vector::new(before.0, before.1) * cut;
        let to = corner + Vector::new(after.0, after.1) * cut;
        if index == 0 {
            path.move_to(from);
        } else {
            path.line_to(from);
        }
        if cut > 0.0 {
            path.quad_to(corner, to);
        }
    }
    path.close();
    path
}

/// The part of a ring between two radii and two turns, with half a gap taken
/// from each of its sides.
fn sector(ring: Ring, (inner, outer): (f64, f64), (from, to): (f64, f64)) -> Path {
    let whole = to - from >= 1.0 - 1e-9;
    // A gap is as wide at the hole as it is outside.
    let turned = |radius: f64| {
        let gap = PART_GAP / 2.0 / (std::f64::consts::TAU * radius.max(1.0));
        if whole || gap * 2.0 > to - from { (from, to) } else { (from + gap, to - gap) }
    };
    let mut path = Path::new();
    let mut arc = |radius: f64, (from, to): (f64, f64), begin: bool| {
        // An arc of a whole turn has no two ends, so it goes in thirds.
        let parts = 3;
        for part in 0..=parts {
            let turn = from + (to - from) * f64::from(part) / f64::from(parts);
            let point = around(ring, radius, turn);
            if part > 0 {
                path.arc_to(Vector::new(radius, radius), 0.0, false, to > from, point);
            } else if begin {
                path.move_to(point);
            } else {
                path.line_to(point);
            }
        }
    };
    arc(outer, turned(outer), true);
    if whole && inner > 0.0 {
        // The hole of a whole ring is a round of its own, the other way.
        arc(inner, (to, from), true);
    } else if inner > 0.0 {
        let (from, to) = turned(inner);
        arc(inner, (to, from), false);
    } else {
        path.line_to(ring.center);
    }
    path.close();
    path
}

/// A curve through `points` that goes over none of them: Fritsch and
/// Carlson's, whose slope at each point is at most three times the lesser of
/// those beside it, and level at a peak.
fn monotone(path: &mut Path, points: &[Point]) {
    let slope = |index: usize| {
        let (one, other) = (points[index], points[index + 1]);
        let across = other.x - one.x;
        if across == 0.0 { 0.0 } else { (other.y - one.y) / across }
    };
    let count = points.len();
    let at = |index: usize| {
        if count < 3 || index == 0 {
            return slope(0);
        }
        if index == count - 1 {
            return slope(count - 2);
        }
        let (before, after) = (slope(index - 1), slope(index));
        if before * after <= 0.0 {
            return 0.0;
        }
        let middle = f64::midpoint(before, after);
        let most = 3.0 * before.abs().min(after.abs());
        middle.signum() * middle.abs().min(most)
    };
    for index in 1..count {
        let (from, to) = (points[index - 1], points[index]);
        let third = (to.x - from.x) / 3.0;
        path.cubic_to(
            Point::new(from.x + third, from.y + third * at(index - 1)),
            Point::new(to.x - third, to.y - third * at(index)),
            to,
        );
    }
}
