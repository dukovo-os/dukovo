// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan of a chart at a size: where the plot is, what its axes run from
//! and to, the words around it laid out, and each series cut to what its
//! pixels show. The painting only draws it.
//!
//! The axis of values stands at the left and time runs to the right in every
//! language; the words around them mirror.

use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::{Laid, Numerals, TextStyle, Weight};

use super::axis::{Axis, Legend};
use super::element::ChartKind;
use super::mark::Shape;
use super::model::{Model, Ruled, Series, Way};
use super::place::Counts;
use super::reduce::{self, Block, Cut};
use super::said;
use super::scale::{Extent, Scale, Set, round_step, whole_step};
use super::ticks::{self, Wall};
use crate::Text;
use crate::widget::{Direction, LayoutCx};

/// Below this width or height a chart is only its marks.
pub(super) const LEAST: Size = Size::new(120.0, 60.0);

/// The room between the plot and the words beside it, and under it.
const BESIDE: f64 = 8.0;
const UNDER: f64 = 6.0;

/// The least room between two labels in a line.
const APART: f64 = 10.0;

/// The room that a tick of the values is given up the chart, and across it.
const TICK_ROOM: f64 = 48.0;
/// The most steps that the values are parted into.
const MOST_STEPS: usize = 10;

/// The most of a chart's height that its legend takes.
const LEGEND_PART: f64 = 0.4;

/// The most items of a series that are looked at to find a place for words.
const LOOKED_AT: usize = 64;

/// The sample of a series in the legend: how wide, and how far from its
/// name; the room between two entries.
pub(super) const SAMPLE: f64 = 28.0;
pub(super) const CHIP: f64 = 13.0;
const TO_NAME: f64 = 7.0;
const TO_NEXT: f64 = 20.0;

/// The squares that show the shades from little to much.
pub(super) const SHADES: usize = 5;

/// How high the strip with the whole data is.
const STRIP: f64 = 36.0;

/// How many items are asked for the words at them: beyond it there is no
/// room for any.
const MOST_WORDS: usize = 200;

/// Words laid out, and where their box begins.
pub(super) struct Label {
    pub(super) laid: Arc<Laid>,
    pub(super) at: Point,
}

impl Label {
    fn rect(&self) -> Rect {
        Rect::new(self.at, self.laid.size())
    }
}

/// The words of a rule.
pub(super) struct Worded {
    pub(super) label: Label,
    /// Whether they lie over the data, and are to have a ground of their
    /// own.
    pub(super) covers: bool,
}

/// Whether the line from `one` to `other` goes through `rect`.
fn crosses(rect: &Rect, one: Point, other: Point) -> bool {
    let (mut first, mut last) = (0.0_f64, 1.0_f64);
    let way = other - one;
    for (at, way, low, high) in
        [(one.x, way.x, rect.left(), rect.right()), (one.y, way.y, rect.top(), rect.bottom())]
    {
        if way == 0.0 {
            if !(low..=high).contains(&at) {
                return false;
            }
            continue;
        }
        let (enters, leaves) = ((low - at) / way, (high - at) / way);
        first = first.max(enters.min(leaves));
        last = last.min(enters.max(leaves));
    }
    first <= last
}

/// What a legend's entry shows beside its name.
#[derive(Clone, Copy)]
pub(super) enum Sample {
    /// The look of the series at this place.
    Series(usize),
    /// The color of the slice at this place.
    Slice(usize),
    /// The shades from little to much.
    Shades,
    /// Nothing: its name says how many more there are.
    More,
}

/// An entry of the legend.
pub(super) struct Entry {
    pub(super) sample: Sample,
    pub(super) place: Rect,
    pub(super) name: Label,
    /// A slice's value, or the greatest amount.
    pub(super) value: Option<Label>,
}

/// A slice of the model with its name and its value laid out.
type Named = (usize, Arc<Laid>, Arc<Laid>);

/// A ring's place.
#[derive(Clone, Copy)]
pub(super) struct Ring {
    pub(super) center: Point,
    pub(super) radius: f64,
}

/// A chart as it is drawn at a size.
pub(super) struct Plan {
    pub(super) plot: Rect,
    pub(super) along: Extent,
    /// What `along` runs over when all of it shows.
    pub(super) whole: Extent,
    pub(super) up: Extent,
    pub(super) up_end: Extent,
    /// The same two for all of the data.
    pub(super) whole_up: Extent,
    pub(super) whole_up_end: Extent,
    /// The strip under the plot with the whole data, if the app asked for
    /// it.
    pub(super) strip: Option<Rect>,
    pub(super) flat: bool,
    /// Whether the axis up the left counts from the top, as categories do.
    pub(super) down: bool,
    /// Where lines go across the plot, from its top, and down it, from its
    /// left.
    pub(super) across: Vec<f64>,
    pub(super) downward: Vec<f64>,
    /// The words of the axes.
    pub(super) labels: Vec<Label>,
    pub(super) legend: Vec<Entry>,
    /// The words of each rule, if they have room.
    pub(super) rules: Vec<Option<Worded>>,
    pub(super) annotations: Vec<Label>,
    pub(super) ring: Option<Ring>,
    pub(super) center: Vec<Label>,
    pub(super) compact: bool,
    /// Whether the words read from the right, as slices then go round.
    pub(super) mirrored: bool,
}

impl Plan {
    /// A plan of nothing but its plot.
    pub(super) fn blank(plot: Rect, flat: bool, compact: bool, mirrored: bool) -> Plan {
        let one = Extent::new(0.0, 1.0);
        Plan {
            plot,
            along: one,
            whole: one,
            up: one,
            up_end: one,
            whole_up: one,
            whole_up_end: one,
            strip: None,
            flat,
            down: false,
            across: Vec::new(),
            downward: Vec::new(),
            labels: Vec::new(),
            legend: Vec::new(),
            rules: Vec::new(),
            annotations: Vec::new(),
            ring: None,
            center: Vec::new(),
            compact,
            mirrored,
        }
    }

    /// Where `along` and `up` are; not numbers where a scale has no place
    /// for them.
    pub(super) fn point(&self, along: f64, up: f64, on_end: bool) -> Point {
        let along = self.along.fraction(along);
        let up = if on_end { self.up_end.fraction(up) } else { self.up.fraction(up) };
        let (x, y) = if self.flat { (up, along) } else { (along, up) };
        let y = if self.down { y } else { 1.0 - y };
        Point::new(
            self.plot.left() + x * self.plot.width(),
            self.plot.top() + y * self.plot.height(),
        )
    }

    /// The place along at `point`.
    pub(super) fn along_at(&self, point: Point) -> f64 {
        let fraction = if self.flat {
            let down = (point.y - self.plot.top()) / self.plot.height();
            if self.down { down } else { 1.0 - down }
        } else {
            (point.x - self.plot.left()) / self.plot.width()
        };
        self.along.value(fraction.clamp(0.0, 1.0))
    }

    /// The rectangle of the square `block`, in places along of `room` each.
    pub(super) fn square(&self, on_end: bool, block: &Block, room: f64) -> Rect {
        let spans = Rect::from_points(
            self.point(block.along, block.low, on_end),
            self.point(block.end, block.high, on_end),
        );
        let center = spans.center();
        let mut size = spans.size;
        if block.end == block.along {
            size.width = self.wide(room);
        }
        if block.low == block.high {
            // Its place up the chart is a category's, or one of rows.
            let up = if on_end { &self.up_end } else { &self.up };
            size.height = self.plot.height() / up.width();
        }
        Rect::new(center - Vector::new(size.width / 2.0, size.height / 2.0), size)
    }

    /// What the series are cut to at `scale` device pixels to a logical one.
    pub(super) fn cut(&self, scale: f64) -> Cut {
        let (along, up, up_end, size) = (self.along, self.up, self.up_end, self.plot.size);
        Cut { along, up, up_end, size, flat: self.flat, scale }
    }

    /// How many pixels of the plot `step` along is.
    pub(super) fn wide(&self, step: f64) -> f64 {
        let length = if self.flat { self.plot.height() } else { self.plot.width() };
        step / self.along.width() * length
    }
}

/// The extent of `way` as `scale` sets it, or as the data has it: with `pad`
/// at each end, or between round values in about `steps`.
fn extent(way: &Way, scale: Option<&Scale>, steps: Option<usize>, pad: f64) -> Extent {
    if way.counts == Counts::Categories {
        let count = way.categories.len().max(1) as f64;
        return Extent::new(-0.5, count - 0.5);
    }
    match scale {
        Some(Scale(Set::Between(low, high))) => Extent::new(*low, *high),
        Some(Scale(Set::Log(low, high))) => Extent::new(*low, *high).by_powers(),
        _ => {
            let (low, high) = way.reach.unwrap_or((0.0, 1.0));
            let pad = match way.counts {
                // One day or moment alone is no part of the years since 1970.
                Counts::Days if low == high => pad.max(1.0),
                Counts::Moments if low == high => pad.max(30.0),
                _ => pad,
            };
            let whole = Extent::new(low - pad, high + pad);
            let round = match way.counts {
                Counts::Numbers => round_step,
                Counts::Whole => whole_step,
                Counts::Lengths => ticks::length_step,
                Counts::Days | Counts::Moments | Counts::Categories => return whole,
            };
            steps.map_or(whole, |steps| whole.rounded(steps, round))
        }
    }
}

/// Whether no label of `ticks` across a plot `width` wide touches the next.
fn are_apart(ticks: &[(f64, Arc<Laid>)], extent: &Extent, width: f64) -> bool {
    ticks.windows(2).all(|pair| {
        let from = |tick: &(f64, Arc<Laid>)| extent.fraction(tick.0) * width;
        let halves = (pair[0].1.size().width + pair[1].1.size().width) / 2.0;
        from(&pair[1]) - from(&pair[0]) >= halves + APART
    })
}

/// What lays a plan out.
struct Planner<'a, 'b, 'c> {
    cx: &'a LayoutCx<'b>,
    kind: &'c ChartKind,
    model: &'c Model,
    wall: Wall,
    /// The labels of axes: small, with digits of one width.
    small: TextStyle,
    /// A line's height in it.
    line: f64,
}

impl Planner<'_, '_, '_> {
    fn lay(&self, words: &Text) -> Arc<Laid> {
        self.cx.line(&self.cx.env().text(words), &self.small, None)
    }

    /// The ticks of an axis with their labels, at most `room` of them.
    fn ticks(&self, extent: &Extent, way: &Way, axis: &Axis, room: usize) -> Vec<(f64, Arc<Laid>)> {
        if axis.hidden || way.reach.is_none() && way.categories.is_empty() {
            return Vec::new();
        }
        let stops = match &axis.ticks {
            Some(ticks) => {
                let first = way.reach.map_or(0.0, |(low, _)| low);
                ticks::asked(extent, way.counts, &ticks.0, room, (first, self.wall))
            }
            None => ticks::ticks(extent, way.counts, room, self.wall),
        };
        let words = |value: f64| match (&axis.write, way.counts) {
            (None, Counts::Categories) => said::words(value, way, axis, self.wall),
            (Some(_), _) => said::words(value, way, axis, self.wall),
            (None, counts) => ticks::words(value, counts, stops.step, extent, self.wall),
        };
        stops.at.iter().map(|value| (*value, self.lay(&words(*value)))).collect()
    }

    /// The ticks of the axis across a plot `width` wide that keep apart:
    /// fewer until none touches the next.
    fn ticks_across(
        &self,
        extent: &Extent,
        way: &Way,
        axis: &Axis,
        width: f64,
    ) -> Vec<(f64, Arc<Laid>)> {
        let mut room = ((width / 40.0) as usize).max(1);
        if way.counts == Counts::Categories {
            room = room.max(way.categories.len().min((width / 12.0) as usize));
        }
        loop {
            let ticks = self.ticks(extent, way, axis, room);
            if room == 1 || are_apart(&ticks, extent, width) {
                return ticks;
            }
            room = (room * 3 / 4).min(ticks.len().saturating_sub(1)).max(1);
        }
    }

    /// Sets what the values run over in a plot `width` wide where bars lie
    /// flat, and gives their ticks: in fewer steps until none touches the
    /// next, as both ends are to have one.
    fn values_across(&self, plan: &mut Plan, width: f64) -> Vec<(f64, Arc<Laid>)> {
        let mut steps = ((width / TICK_ROOM) as usize).clamp(1, MOST_STEPS);
        loop {
            self.extents(plan, steps);
            let ticks = self.ticks(&plan.up, &self.model.up, &self.kind.x_axis, steps + 1);
            if steps == 1 || are_apart(&ticks, &plan.up, width) {
                return ticks;
            }
            steps -= 1;
        }
    }

    /// The entries of a legend that flows under the plot in lines as wide as
    /// `size`, from the chart's top, and its height.
    fn legend(&self, size: Size) -> (Vec<Entry>, f64) {
        let width = size.width;
        let named = self.model.series.iter().filter(|series| series.name.is_some()).count();
        let shaded = self.model.shades.is_some();
        if self.kind.legend == Legend::Hidden || (named < 2 && !shaded) {
            return (Vec::new(), 0.0);
        }
        let style = TextStyle::body();
        let lay = |words: &Text| self.cx.line(&self.cx.env().text(words), &style, None);
        let line = lay(&Text::verbatim("0")).size().height;
        let mut entries: Vec<Entry> = Vec::new();
        let (mut start, mut top) = (0.0, 0.0);
        // `place` turns a place from the start edge into one from the left.
        let mirrored = self.cx.direction() == Direction::RightToLeft;
        let place = |start: f64, wide: f64| if mirrored { width - start - wide } else { start };
        let mut put = |sample: Sample, name: Arc<Laid>, value: Option<Arc<Laid>>| {
            let wide = match sample {
                Sample::Series(index) if self.model.series[index].shape != Shape::Point => SAMPLE,
                Sample::Series(_) | Sample::Slice(_) => CHIP,
                Sample::Shades => (CHIP + 2.0) * SHADES as f64 - 2.0,
                Sample::More => 0.0,
            };
            let name_wide = name.size().width;
            let value_wide = value.as_ref().map_or(0.0, |value| value.size().width + TO_NAME);
            let whole = wide + TO_NAME + name_wide + value_wide;
            if start > 0.0 && start + whole > width {
                start = 0.0;
                top += line + 4.0;
            }
            // The least amount stands before the shades, the greatest after.
            let (sample_at, name_at) = match sample {
                Sample::Shades => (start + name_wide + TO_NAME, start),
                _ => (start, start + wide + TO_NAME),
            };
            entries.push(Entry {
                sample,
                place: Rect::new(Point::new(place(sample_at, wide), top), Size::new(wide, line)),
                name: Label { at: Point::new(place(name_at, name_wide), top), laid: name },
                value: value.map(|value| Label {
                    at: Point::new(
                        place(start + whole - value.size().width, value.size().width),
                        top,
                    ),
                    laid: value,
                }),
            });
            start += whole + TO_NEXT;
        };
        if named >= 2 {
            for (index, series) in self.model.series.iter().enumerate() {
                if let Some(name) = &series.name {
                    put(Sample::Series(index), lay(name), None);
                }
            }
        }
        if let Some((least, most)) = self.model.shades {
            let rounded = |amount| ticks::number(ticks::rounded(amount, most - least));
            let (least, most) = (rounded(least), rounded(most));
            put(Sample::Shades, lay(&least), Some(lay(&most)));
        }
        let rows = (size.height * LEGEND_PART / (line + 4.0)).floor().max(1.0);
        let all = entries.len();
        let last = (rows - 1.0) * (line + 4.0);
        entries.retain(|entry| entry.name.at.y <= last);
        while entries.len() < all {
            // How many have no room stands after the last that has.
            let count = Text::message("dukui-chart-more").arg("count", all - entries.len());
            let laid = lay(&count);
            let end = entries.last().map_or(0.0, |entry| {
                let name = entry.name.rect();
                TO_NEXT + if mirrored { width - name.left() } else { name.right() }
            });
            let wide = laid.size().width;
            if end + wide <= width || entries.is_empty() {
                let place = Rect::new(Point::new(0.0, last), Size::new(0.0, line));
                let at = if mirrored { width - end - wide } else { end };
                let name = Label { at: Point::new(at, last), laid };
                entries.push(Entry { sample: Sample::More, place, name, value: None });
                break;
            }
            entries.pop();
        }
        let high = entries.last().map_or(0.0, |entry| entry.name.at.y + line);
        (entries, high)
    }

    /// The words at the items of each mark that has some, those that keep
    /// apart from the others.
    fn annotate(&self, plan: &mut Plan) {
        let mut taken: Vec<Rect> = Vec::new();
        for series in &self.model.series {
            let words = series.layer.and_then(|layer| self.kind.layers[layer].annotate.as_ref());
            let Some(words) = words else { continue };
            let steps = reduce::seen(series, &plan.along);
            if steps.len() > MOST_WORDS {
                continue;
            }
            for step in steps {
                let (along, (_, high)) = (series.along(step), series.low_high(step));
                let at = plan.point(along, high, series.on_end);
                let Some(words) = words.at(series.item(step)) else { continue };
                // What stands beyond a scale that the app set is not there.
                if !(at.x.is_finite() && plan.plot.outset(1.0).contains(at)) {
                    continue;
                }
                let laid = self.lay(&words);
                let size = laid.size();
                let gap = if series.shape == Shape::Point { 7.0 } else { 3.0 };
                let at = if plan.flat {
                    Point::new(at.x + gap, at.y - size.height / 2.0)
                } else {
                    Point::new(at.x - size.width / 2.0, at.y - size.height - gap)
                };
                let label = Label { laid, at };
                let rect = label.rect();
                if taken.iter().all(|other| other.intersect(&rect).is_none()) {
                    taken.push(rect);
                    plan.annotations.push(label);
                }
            }
        }
    }

    /// How many items of the data `rect` would lie over.
    fn covered(&self, plan: &Plan, rect: &Rect) -> usize {
        let of = |series: &Series| {
            // A bar is as wide as its part of its place.
            let beside =
                if series.shape == Shape::Bar { plan.wide(self.model.step) / 3.0 } else { 2.0 };
            let (x, y) = if plan.flat { (2.0, beside) } else { (beside, 2.0) };
            let room = Rect::new(
                rect.origin - Vector::new(x, y),
                Size::new(rect.width() + 2.0 * x, rect.height() + 2.0 * y),
            );
            let ends = [
                plan.along_at(room.origin),
                plan.along_at(Point::new(room.right(), room.bottom())),
            ];
            let first = series.first_from(ends[0].min(ends[1])).saturating_sub(1);
            let last = (series.first_from(ends[0].max(ends[1])) + 1).min(series.len());
            let every = ((last - first) / LOOKED_AT).max(1);
            let mut before = None;
            let covers = |step: &usize| {
                let (along, (low, high)) = (series.along(*step), series.low_high(*step));
                let at = plan.point(along, high, series.on_end);
                let from = match series.shape {
                    Shape::Line | Shape::Area => before.unwrap_or(at),
                    Shape::Bar => plan.point(along, low, series.on_end),
                    _ => at,
                };
                let is_there = [at.x, at.y, from.x, from.y].iter().all(|place| place.is_finite());
                before = is_there.then_some(at);
                is_there && crosses(&room, from, at)
            };
            (first..last).step_by(every).filter(covers).count()
        };
        self.model.series.iter().map(of).sum()
    }

    /// Where the words of `rule`, `size` large, may stand, the best first;
    /// none where it is out of view or has no room.
    fn places_for(&self, plan: &Plan, rule: &Ruled, size: Size) -> Vec<Point> {
        let plot = plan.plot;
        let along = rule.across != plan.flat;
        let place = |value: f64| {
            if along {
                plan.point(value, plan.up.low, false)
            } else {
                plan.point(plan.along.low, value, rule.on_end)
            }
        };
        let (from, to) = (place(rule.at), place(rule.end.unwrap_or(rule.at)));
        if size.width > plot.width() || size.height > plot.height() {
            return Vec::new();
        }
        // From the end of a line of words to its start.
        let (left, right) = (plot.left() + 4.0, plot.right() - size.width - 4.0);
        let sides = if self.cx.direction() == Direction::RightToLeft {
            [left, right, f64::midpoint(left, right)]
        } else {
            [right, left, f64::midpoint(left, right)]
        };
        let (first, last) = if rule.across {
            (from.x.min(to.x).max(plot.left()), from.x.max(to.x).min(plot.right()))
        } else {
            (from.y.min(to.y).max(plot.top()), from.y.max(to.y).min(plot.bottom()))
        };
        // A line at a value that has no place, or none in view.
        if !(from.x.is_finite() && from.y.is_finite() && first <= last) {
            return Vec::new();
        }
        let across_sides = |tops: &[f64]| {
            sides.iter().flat_map(|left| tops.iter().map(|top| Point::new(*left, *top))).collect()
        };
        let mut places: Vec<Point> = match (rule.across, rule.end) {
            (true, Some(_)) => {
                if last - first < size.width {
                    return Vec::new();
                }
                let left = f64::midpoint(first, last) - size.width / 2.0;
                let tops = (0..LOOKED_AT).map(|line| plot.top() + 10.0 + 8.0 * line as f64);
                tops.map(|top| Point::new(left, top)).collect()
            }
            (true, None) => {
                let tops =
                    [plot.top(), plot.bottom() - size.height, plot.center().y - size.height / 2.0];
                let beside = [first + 4.0, first - 4.0 - size.width];
                tops.iter().flat_map(|top| beside.map(|left| Point::new(left, *top))).collect()
            }
            (false, Some(_)) => across_sides(&[
                first + 2.0,
                last - size.height - 2.0,
                f64::midpoint(first, last) - size.height / 2.0,
            ]),
            (false, None) => across_sides(&[first - size.height - 2.0, first + 3.0]),
        };
        let within = plot.outset(1.0);
        places.retain(|at| {
            let end = Point::new(at.x + size.width, at.y + size.height);
            within.contains(*at) && within.contains(end)
        });
        places
    }

    /// The words of each rule, each where it lies over the fewest items of
    /// the data and over none of the other rules.
    fn rule_words(&self, plan: &Plan) -> Vec<Option<Worded>> {
        let rules = &self.model.rules;
        // The lines themselves, which words are not to stand on.
        let mut taken: Vec<(usize, Rect)> = Vec::new();
        for (index, rule) in rules.iter().enumerate().filter(|(_, rule)| rule.end.is_none()) {
            let plot = plan.plot;
            let at = if rule.across == plan.flat {
                plan.point(plan.along.low, rule.at, rule.on_end)
            } else {
                plan.point(rule.at, plan.up.low, false)
            };
            taken.push(if rule.across {
                (index, Rect::new(Point::new(at.x, plot.top()), Size::new(1.0, plot.height())))
            } else {
                (index, Rect::new(Point::new(plot.left(), at.y), Size::new(plot.width(), 1.0)))
            });
        }
        let mut labels: Vec<Option<Worded>> = rules.iter().map(|_| None).collect();
        // A line has fewer places for its words than a span, so it is first.
        let (lines, spans): (Vec<usize>, Vec<usize>) =
            (0..rules.len()).partition(|index| rules[*index].end.is_none());
        for index in lines.into_iter().chain(spans) {
            let Some(words) = &rules[index].words else { continue };
            let laid = self.lay(words);
            let size = laid.size();
            let cost = |at: &Point| {
                let rect = Rect::new(*at, size);
                let others = taken
                    .iter()
                    .filter(|(of, other)| *of != index && other.intersect(&rect).is_some());
                (others.count(), self.covered(plan, &rect))
            };
            let places = self.places_for(plan, &rules[index], size);
            let costs = places.into_iter().map(|at| (cost(&at), at));
            let Some((cost, at)) = costs.min_by_key(|(cost, _)| *cost) else { continue };
            let label = Label { laid, at };
            taken.push((index, label.rect()));
            labels[index] = Some(Worded { label, covers: cost != (0, 0) });
        }
        labels
    }

    /// A pie or ring, with its legend beside it.
    fn ring(&self, size: Size, compact: bool) -> Plan {
        let style = TextStyle::body();
        let bold = TextStyle::body().weight(Weight::Semibold).numerals(Numerals::Tabular);
        let model = self.model;
        let way = Way::default();
        let shown = !compact && self.kind.legend == Legend::Automatic;
        let lines: Vec<Named> = model
            .slices
            .iter()
            .enumerate()
            .filter(|(_, slice)| shown && slice.level == 0)
            .map(|(index, slice)| {
                let value = said::words(slice.value, &way, &self.kind.y_axis, self.wall);
                let env = self.cx.env();
                let name = self.cx.line(&env.text(&slice.name), &style, None);
                (index, name, self.cx.line(&env.text(&value), &bold, None))
            })
            .collect();
        let widest = |of: fn(&Named) -> f64| lines.iter().map(of).fold(0.0, f64::max);
        let names = widest(|line| line.1.size().width);
        let values = widest(|line| line.2.size().width);
        let line = widest(|line| line.1.size().height) + 8.0;
        let beside = CHIP + TO_NAME + names + 2.0 * TO_NEXT + values;
        let room = size.width - beside - TO_NEXT;
        let fits =
            !lines.is_empty() && room >= LEAST.height && line * lines.len() as f64 <= size.height;
        let across = if fits { room.min(size.height) } else { size.width.min(size.height) };
        let radius = (across / 2.0 - 2.0).max(1.0);
        let whole = if fits { across + TO_NEXT + beside } else { across };
        let mirrored = self.cx.direction() == Direction::RightToLeft;
        let place = |start: f64, wide: f64| {
            let start = start + ((size.width - whole) / 2.0).max(0.0);
            if mirrored { size.width - start - wide } else { start }
        };
        let center = Point::new(place(0.0, across) + across / 2.0, size.height / 2.0);
        let mut legend = Vec::new();
        if fits {
            let mut top = (size.height - line * lines.len() as f64) / 2.0;
            for (index, name, value) in lines {
                let start = across + TO_NEXT;
                let middle = |laid: &Laid| top + (line - laid.size().height) / 2.0;
                legend.push(Entry {
                    sample: Sample::Slice(index),
                    place: Rect::new(Point::new(place(start, CHIP), top), Size::new(CHIP, line)),
                    name: Label {
                        at: Point::new(
                            place(start + CHIP + TO_NAME, name.size().width),
                            middle(&name),
                        ),
                        laid: name,
                    },
                    value: Some(Label {
                        at: Point::new(
                            place(whole - value.size().width, value.size().width),
                            middle(&value),
                        ),
                        laid: value,
                    }),
                });
                top += line;
            }
        }
        let mut plan = self.empty(Rect::new(Point::new(0.0, 0.0), size), compact);
        plan.ring = Some(Ring { center, radius });
        plan.legend = legend;
        if let Some((value, words)) = self.kind.center.as_ref().filter(|_| !compact) {
            let env = self.cx.env();
            let value =
                self.cx.line(&env.text(value), &TextStyle::display().weight(Weight::Bold), None);
            let words = self.lay(words);
            let (over, under) = (value.size(), words.size());
            let hole = 2.0 * radius * model.inner;
            // Words wider than the hole would lie on the ring.
            if over.width.max(under.width) < hole && over.height + under.height < hole {
                let top = center.y - (over.height + under.height) / 2.0;
                let at = |size: Size, top: f64| Point::new(center.x - size.width / 2.0, top);
                plan.center = vec![
                    Label { at: at(over, top), laid: value },
                    Label { at: at(under, top + over.height), laid: words },
                ];
            }
        }
        plan
    }

    fn empty(&self, plot: Rect, compact: bool) -> Plan {
        let mirrored = self.cx.direction() == Direction::RightToLeft;
        Plan::blank(plot, self.model.flat, compact, mirrored)
    }

    /// The steps that values up a plot `height` high are parted into: no more
    /// than leave each label its line.
    fn steps(&self, height: f64) -> usize {
        let fit = (height / (self.line * 1.2)) as usize;
        ((height / TICK_ROOM) as usize).max(2).min(fit.saturating_sub(1)).clamp(1, MOST_STEPS)
    }

    /// Sets what the axes run from and to, the values in about `steps`.
    fn extents(&self, plan: &mut Plan, steps: usize) {
        let (model, scales) = (self.model, &self.kind.scales);
        let (along, up) = if model.flat { (&scales.y, &scales.x) } else { (&scales.x, &scales.y) };
        let shape = |wanted: Shape| model.series.iter().any(|series| series.shape == wanted);
        let spans =
            model.series.iter().any(|series| series.len() > 0 && series.along_end(0).is_some());
        let pad = match model.along.reach {
            // A bar or a square has half its room on each side of its place.
            _ if (shape(Shape::Bar) || shape(Shape::Rect)) && !spans => model.step / 2.0,
            Some((low, high)) if shape(Shape::Point) => (high - low) * 0.05,
            _ => 0.0,
        };
        plan.whole = extent(&model.along, along.as_ref(), None, pad);
        let shown = self.kind.visible.as_ref();
        let shown =
            shown.and_then(|(from, to)| Some((from.along(&model.along)?, to.along(&model.along)?)));
        plan.along = match shown {
            Some((from, to)) if from < to => {
                let half = if model.along.counts == Counts::Categories { 0.5 } else { pad };
                let low = (from - half).max(plan.whole.low);
                let high = (to + half).min(plan.whole.high);
                if low < high { Extent { low, high, ..plan.whole } } else { plan.whole }
            }
            _ => plan.whole,
        };
        let (low, high) = (plan.along.low, plan.along.high);
        let is_part = plan.along != plan.whole;
        // The values are fitted to the part that shows, unless the app says
        // what they run over.
        let fitted = |way: &Way, scale: Option<&Scale>, on_end: bool| {
            let whole = extent(way, scale, Some(steps), 0.0);
            if !is_part || scale.is_some() || way.counts == Counts::Categories {
                return (whole, whole);
            }
            let reach = model.reach_between(low, high, on_end).or(way.reach);
            let part = Way { counts: way.counts, reach, categories: Vec::new() };
            (whole, extent(&part, None, Some(steps), 0.0))
        };
        (plan.whole_up, plan.up) = fitted(&model.up, up.as_ref(), false);
        (plan.whole_up_end, plan.up_end) = fitted(&model.up_end, scales.y_end.as_ref(), true);
        let vertical = if model.flat { &model.along } else { &model.up };
        plan.down = vertical.counts == Counts::Categories;
    }

    /// A chart with its axes.
    fn axes(&self, size: Size, compact: bool) -> Plan {
        let model = self.model;
        if compact {
            let whole = Rect::new(Point::new(0.0, 0.0), size).inset(2.0);
            let mut plan = self.empty(whole, true);
            self.extents(&mut plan, self.steps(whole.height()));
            plan.rules = model.rules.iter().map(|_| None).collect();
            return plan;
        }
        let kind = self.kind;
        let (mut legend, legend_high) = self.legend(size);
        let title = |axis: &Axis| axis.title.as_ref().filter(|_| !axis.hidden).map(|t| self.lay(t));
        let titles = (title(&kind.x_axis), title(&kind.y_axis), title(&kind.y_axis_end));
        let over = if titles.1.is_some() || titles.2.is_some() {
            self.line * 1.5 + 2.0
        } else {
            (self.line / 2.0).ceil()
        };
        let across_high = if kind.x_axis.hidden { 0.0 } else { self.line + UNDER };
        let title_high = if titles.0.is_some() { self.line } else { 0.0 };
        let legend_room = if legend.is_empty() { 0.0 } else { legend_high + 2.0 * UNDER };
        let strip_room = if kind.overview && !model.flat { STRIP + 2.0 * UNDER } else { 0.0 };
        let under = across_high + title_high + strip_room + legend_room;
        let height = (size.height - over - under).max(1.0);
        let mut plan = self.empty(Rect::default(), false);
        let steps = self.steps(height);
        self.extents(&mut plan, steps);

        // The labels of the values say how wide the plot may be.
        let (upward, across) =
            if model.flat { (&model.along, &model.up) } else { (&model.up, &model.along) };
        let up_extent = if model.flat { plan.along } else { plan.up };
        let room = if upward.counts == Counts::Categories {
            ((height / (self.line * 1.2)) as usize).max(1)
        } else {
            steps + 1
        };
        let left = self.ticks(&up_extent, upward, &kind.y_axis, room);
        let ended = model.up_end.reach.is_some();
        let right = if ended {
            self.ticks(&plan.up_end, &model.up_end, &kind.y_axis_end, steps + 1)
        } else {
            Vec::new()
        };
        let widest = |ticks: &[(f64, Arc<Laid>)]| {
            ticks.iter().map(|(_, laid)| laid.size().width.ceil()).fold(0.0, f64::max)
        };
        let before = if left.is_empty() { 0.0 } else { widest(&left) + BESIDE };
        let after = if right.is_empty() { 0.0 } else { widest(&right) + BESIDE };
        let width = (size.width - before - after).max(1.0);
        plan.plot = Rect::new(Point::new(before, over), Size::new(width, height));
        let below = if model.flat {
            self.values_across(&mut plan, width)
        } else {
            self.ticks_across(&plan.along, across, &kind.x_axis, width)
        };
        let across_extent = if model.flat { plan.up } else { plan.along };

        let plot = plan.plot;
        let from_top =
            |fraction: f64| plot.top() + if plan.down { fraction } else { 1.0 - fraction } * height;
        for (value, laid) in left {
            let y = from_top(up_extent.fraction(value));
            let at = Point::new(before - BESIDE - laid.size().width, y - laid.size().height / 2.0);
            if upward.counts != Counts::Categories {
                plan.across.push(y);
            }
            plan.labels.push(Label { laid, at });
        }
        for (value, laid) in right {
            let y = plot.bottom() - plan.up_end.fraction(value) * height;
            let at = Point::new(plot.right() + BESIDE, y - laid.size().height / 2.0);
            plan.labels.push(Label { laid, at });
        }
        for (value, laid) in below {
            let x = plot.left() + across_extent.fraction(value) * width;
            let wide = laid.size().width;
            // The first and the last keep within the chart.
            let start = (x - wide / 2.0).min(size.width - wide).max(0.0);
            plan.downward.push(x);
            plan.labels.push(Label { laid, at: Point::new(start, plot.bottom() + UNDER) });
        }
        let shows = |axis: &Axis, best: bool| axis.grid.unwrap_or(best) && !axis.hidden;
        if !shows(&kind.y_axis, true) {
            plan.across.clear();
        }
        if !shows(&kind.x_axis, model.flat) {
            plan.downward.clear();
        }
        if let Some(laid) = titles.1 {
            plan.labels.push(Label { laid, at: Point::new(0.0, 0.0) });
        }
        if let Some(laid) = titles.2 {
            let at = Point::new(size.width - laid.size().width, 0.0);
            plan.labels.push(Label { laid, at });
        }
        if let Some(laid) = titles.0 {
            // In the middle, as at the end it would read as the unit of the
            // label over it alone.
            let left = (plot.center().x - laid.size().width / 2.0).max(0.0);
            let at = Point::new(left, plot.bottom() + across_high);
            plan.labels.push(Label { laid, at });
        }
        let down = plot.bottom() + across_high + title_high;
        if strip_room > 0.0 {
            let at = Point::new(plot.left(), down + 2.0 * UNDER);
            plan.strip = Some(Rect::new(at, Size::new(plot.width(), STRIP)));
        }
        let down = down + strip_room + 2.0 * UNDER;
        for entry in &mut legend {
            entry.place.origin.y += down;
            entry.name.at.y += down;
            if let Some(value) = &mut entry.value {
                value.at.y += down;
            }
        }
        plan.legend = legend;
        plan.rules = self.rule_words(&plan);
        self.annotate(&mut plan);
        plan
    }
}

/// The plan of `model` as `kind` describes it, in `size`. A chart that
/// `waits` for its first data does not say that there is none.
pub(super) fn plan(
    cx: &LayoutCx<'_>,
    kind: &ChartKind,
    model: &Model,
    size: Size,
    (wall, waits): (Wall, bool),
) -> Plan {
    let small = TextStyle::caption().numerals(Numerals::Tabular);
    let line = cx.line("0", &small, None).size().height;
    let planner = Planner { cx, kind, model, wall, small, line };
    let compact = kind.compact || size.width < LEAST.width || size.height < LEAST.height;
    let is_pie = kind.layers.iter().any(|layer| layer.shape == Shape::Sector);
    let mut plan = if is_pie { planner.ring(size, compact) } else { planner.axes(size, compact) };
    let reads = |way: &Way| way.reach.is_some();
    if model.slices.is_empty() && !reads(&model.up) && !reads(&model.up_end) && !compact && !waits {
        let laid = planner.lay(&Text::message("dukui-chart-empty"));
        let (center, size) = (plan.plot.center(), laid.size());
        let at = center - Vector::new(size.width / 2.0, size.height / 2.0);
        plan.labels.push(Label { laid, at });
    }
    plan
}
