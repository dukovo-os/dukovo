// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Marks: how a chart draws the items of a list (section 13.5 of the
//! design). A mark holds the functions an app gives as lanes, and what else
//! it says as plain values, in a [`Layer`], which no longer knows the types
//! of the app.

use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::time::Duration;

use super::lane::{Amounts, Gather, Lane, Places, Points, SeriesKey, Source, Split};
use super::place::{Place, Placing};
use super::rows::Data;
use crate::Text;
use crate::style::{DataColor, Token};

/// How a layer draws its items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A line through them.
    Line,
    /// The area under a line, or between two.
    Area,
    /// A bar for each.
    Bar,
    /// A point for each.
    Point,
    /// A rectangle for each.
    Rect,
    /// A slice of a ring for each.
    Sector,
    /// One line at an x.
    RuleX,
    /// One line at a y.
    RuleY,
    /// A shaded span of x.
    BandX,
    /// A shaded span of y.
    BandY,
}

/// Says how a line goes from one item to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Curve {
    /// Straight.
    #[default]
    Linear,
    /// Smooth, and never past the items' own values.
    Monotone,
    /// Level until the next item, for what holds until it is read again.
    Step,
}

/// How series at the same place share it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sharing {
    /// Bars of several series stand side by side, and all else is drawn
    /// over one another.
    #[default]
    Each,
    /// One on top of the other.
    Stacked,
}

/// A mark with the app's types gone: what the model of the chart is made of.
#[derive(Clone)]
pub struct Layer {
    pub(super) shape: Shape,
    pub(super) points: Lane<Points>,
    /// How many items there are.
    pub(super) count: usize,
    pub(super) name: Option<Text>,
    pub(super) split: Option<Lane<Split>>,
    pub(super) size: Option<Lane<Amounts>>,
    pub(super) shade: Option<Lane<Amounts>>,
    pub(super) level: Option<Lane<Amounts>>,
    pub(super) colors: Option<Lane<Vec<DataColor>>>,
    pub(super) sharing: Sharing,
    pub(super) curve: Curve,
    /// The part of a ring's radius that is empty.
    pub(super) inner: f64,
    /// The longest step a line of moments crosses, in seconds.
    pub(super) gap_after: Option<f64>,
    pub(super) token: Option<Token>,
    pub(super) end_axis: bool,
    pub(super) label: Option<Text>,
    pub(super) annotate: Option<Source<Text>>,
    pub(super) item_name: Option<Source<Text>>,
}

/// Whether `now` says what `before` did, taking over what that gathered.
fn same_lane<L: PartialEq>(now: &mut Option<Lane<L>>, before: &Option<Lane<L>>) -> bool {
    match (now, before) {
        (Some(now), Some(before)) => now.same_as(before),
        (None, None) => true,
        _ => false,
    }
}

impl Layer {
    fn new(shape: Shape, points: Lane<Points>, count: usize) -> Layer {
        Layer {
            shape,
            points,
            count,
            name: None,
            split: None,
            size: None,
            shade: None,
            level: None,
            colors: None,
            sharing: Sharing::Each,
            curve: Curve::Linear,
            inner: 0.0,
            gap_after: None,
            token: None,
            end_axis: false,
            label: None,
            annotate: None,
            item_name: None,
        }
    }

    /// Whether it draws what `before`, the layer in its place in an earlier
    /// view, drew. What that one gathered is taken over where a lane is the
    /// same, so every lane is looked at whatever the first of them say.
    pub(super) fn same_as(&mut self, before: &Layer) -> bool {
        let lanes = [
            self.points.same_as(&before.points),
            same_lane(&mut self.split, &before.split),
            same_lane(&mut self.size, &before.size),
            same_lane(&mut self.shade, &before.shade),
            same_lane(&mut self.level, &before.level),
            same_lane(&mut self.colors, &before.colors),
        ];
        lanes.iter().all(|same| *same)
            && self.shape == before.shape
            && self.count == before.count
            && self.name == before.name
            && self.sharing == before.sharing
            && self.curve == before.curve
            && self.inner == before.inner
            && self.gap_after == before.gap_after
            && self.token == before.token
            && self.end_axis == before.end_axis
            && self.label == before.label
            && self.annotate == before.annotate
            && self.item_name == before.item_name
    }

    /// Gathers every lane, so that nothing is left to map.
    pub(super) fn gather(&self) {
        self.points.read();
        if let Some(split) = &self.split {
            split.read();
        }
        for amounts in [&self.size, &self.shade, &self.level].into_iter().flatten() {
            amounts.read();
        }
        if let Some(colors) = &self.colors {
            colors.read();
        }
    }
}

/// Draws the items of `D`, whose x is an `X` and whose y is a `Y`: what
/// [`line_mark`] and its kin make, for [`chart!`](crate::chart!).
#[must_use]
pub struct Mark<D, X, Y> {
    data: D,
    layer: Layer,
    /// The x of each item as the app has it, for the commands it sends.
    exact: Source<Option<X>>,
    _up: PhantomData<fn() -> Y>,
}

/// The mark `shape` for each item of `data`.
fn mark<D, X, Y, F>(shape: Shape, data: D, place: F) -> Mark<D, X::Place, Y::Place>
where
    D: Data,
    X: Placing,
    Y: Placing,
    F: Fn(&D::Item) -> (X, Y) + Clone + Send + Sync + 'static,
{
    let across = place.clone();
    let exact = data.at(move |item| across(item).0.span().map(|(start, _)| start));
    let layer = Layer::new(shape, data.lane(place), data.count());
    Mark { data, layer, exact, _up: PhantomData }
}

macro_rules! marks {
    ($($(#[$doc:meta])* $name:ident, $shape:ident;)*) => {$(
        $(#[$doc])*
        pub fn $name<D, X, Y, F>(data: D, place: F) -> Mark<D, X::Place, Y::Place>
        where
            D: Data,
            X: Placing,
            Y: Placing,
            F: Fn(&D::Item) -> (X, Y) + Clone + Send + Sync + 'static,
        {
            mark(Shape::$shape, data, place)
        }
    )*};
}

marks! {
    /// A line through the items of `data`, in the order of their x. `place`
    /// gives each item's x and y; a y of `None` breaks the line.
    line_mark, Line;
    /// The area under a line through the items, or between two lines when
    /// `place` gives a range of y.
    area_mark, Area;
    /// A bar for each item, from zero to its y. With categories for y the
    /// bars lie flat.
    bar_mark, Bar;
    /// A point for each item, whose shape is its series'.
    point_mark, Point;
    /// A rectangle for each item: a category or a range across, and one up.
    rect_mark, Rect;
    /// A slice of a pie for each item: `place` gives its category and its
    /// value. The slices follow the order of `data` from the top.
    sector_mark, Sector;
}

/// The methods every mark's layer is told things by.
macro_rules! told {
    () => {
        /// Draws it in `token` in place of its series' color.
        pub fn color(mut self, token: Token) -> Self {
            self.layer.token = Some(token);
            self
        }

        /// Scales it by the axis at the end, which
        /// [`Chart::y_axis_end`](super::Chart::y_axis_end) describes.
        pub fn on_end_axis(mut self) -> Self {
            self.layer.end_axis = true;
            self
        }
    };
}

impl<D: Data, X: Place, Y> Mark<D, X, Y> {
    told!();

    /// Names what the mark draws, for the legend and the reader. A chart of
    /// two series or more tells them apart by color, shape and dash. Marks
    /// with the same name are one series: points on their line.
    pub fn series(mut self, name: impl Into<Text>) -> Self {
        self.layer.name = Some(name.into());
        self
    }

    /// Splits the mark into a series for each key that `key` gives: a
    /// category, a text or a number.
    pub fn series_by<K: Place>(
        mut self,
        key: impl Fn(&D::Item) -> K + Send + Sync + 'static,
    ) -> Self {
        self.layer.split = Some(self.data.lane(move |item: &D::Item| SeriesKey(key(item))));
        self
    }

    /// Puts bars and areas of several series on top of one another.
    pub fn stacked(mut self) -> Self {
        self.layer.sharing = Sharing::Stacked;
        self
    }

    /// Shapes a line, or an area's edge.
    pub fn curve(mut self, curve: Curve) -> Self {
        self.layer.curve = curve;
        self
    }

    /// Sizes each point by the number `size` gives, by its area.
    pub fn size_by(mut self, size: impl Fn(&D::Item) -> f64 + Send + Sync + 'static) -> Self {
        self.layer.size = Some(self.data.lane(size));
        self
    }

    /// Shades each rectangle or bar from little to much by the number
    /// `amount` gives. The legend shows the lowest and the highest.
    pub fn shade_by(mut self, amount: impl Fn(&D::Item) -> f64 + Send + Sync + 'static) -> Self {
        self.layer.shade = Some(self.data.lane(amount));
        self
    }

    /// Draws each item in a color of the person's data, made light or dark
    /// enough to stand out from the chart's ground.
    pub fn color_by<K: Into<DataColor>>(
        mut self,
        color: impl Fn(&D::Item) -> K + Send + Sync + 'static,
    ) -> Self {
        self.layer.colors = Some(self.data.lane(move |item: &D::Item| color(item).into()));
        self
    }

    /// Leaves the middle of a pie empty, to `fraction` of its radius, from 0
    /// to 0.9: a ring, which has room for
    /// [`Chart::center`](super::Chart::center).
    pub fn inner_radius(mut self, fraction: f64) -> Self {
        self.layer.inner = if fraction.is_finite() { fraction.clamp(0.0, 0.9) } else { 0.0 };
        self
    }

    /// Places each slice on the ring that `level` gives, from 0 for the
    /// innermost. A slice stands within the last one before it that is a
    /// level further in: a folder is followed by what it holds.
    pub fn level(mut self, level: impl Fn(&D::Item) -> usize + Send + Sync + 'static) -> Self {
        // Rings beyond a few hundred have no room, so the cast loses none.
        self.layer.level = Some(self.data.lane(move |item: &D::Item| level(item) as f64));
        self
    }

    /// Breaks a line of moments where two items are more than `longest`
    /// apart: nothing was read between them.
    pub fn gap_after(mut self, longest: Duration) -> Self {
        self.layer.gap_after = Some(longest.as_secs_f64());
        self
    }

    /// Writes what `words` gives at each item, where there is room.
    pub fn annotate(mut self, words: impl Fn(&D::Item) -> Text + Send + Sync + 'static) -> Self {
        self.layer.annotate = Some(self.data.at(words));
        self
    }

    /// Names each item for the screen reader and the readout, where its x
    /// does not: a process's name.
    pub fn item_name(mut self, name: impl Fn(&D::Item) -> Text + Send + Sync + 'static) -> Self {
        self.layer.item_name = Some(self.data.at(name));
        self
    }
}

/// Stands for no type of x: a line at a y fits any chart.
pub enum AnyX {}

/// A line or a shaded span across the chart at a value: what [`rule_x`],
/// [`rule_y`], [`band_x`] and [`band_y`] make.
#[must_use]
pub struct Rule<X> {
    layer: Layer,
    _across: PhantomData<fn() -> X>,
}

/// A rule at `at`, or from it to `end`, in the direction of `shape`.
fn rule<P: Place, X>(shape: Shape, at: P, end: Option<P>) -> Rule<X> {
    let across = matches!(shape, Shape::RuleX | Shape::BandX);
    let mut places = match end {
        Some(end) => <(RangeInclusive<P>, f64)>::gather([(at..=end, f64::NAN)].into_iter()).x,
        None => <(P, f64)>::gather([(at, f64::NAN)].into_iter()).x,
    };
    if let (Some(&start), Some(end)) = (places.at.first(), &mut places.end)
        && end.first().is_some_and(|end| *end < start)
    {
        // A span given the wrong way round is the same span.
        std::mem::swap(&mut places.at, end);
    }
    let points = if across {
        Points { x: places, y: Places::default() }
    } else {
        Points { x: Places::default(), y: places }
    };
    Rule { layer: Layer::new(shape, Lane::now(points), 1), _across: PhantomData }
}

/// A line from the top to the bottom at an x: now, a day that changed
/// something.
pub fn rule_x<X: Place>(x: X) -> Rule<X> {
    rule(Shape::RuleX, x, None)
}

/// A line across the chart at a y: a goal, an average, a limit.
pub fn rule_y<Y: Place>(y: Y) -> Rule<AnyX> {
    rule(Shape::RuleY, y, None)
}

/// A shaded span of x with words of its own: when a device was asleep.
pub fn band_x<X: Place>(range: RangeInclusive<X>) -> Rule<X> {
    let (start, end) = range.into_inner();
    rule(Shape::BandX, start, Some(end))
}

/// A shaded span of y with words of its own: the healthy range.
pub fn band_y<Y: Place>(range: RangeInclusive<Y>) -> Rule<AnyX> {
    let (start, end) = range.into_inner();
    rule(Shape::BandY, start, Some(end))
}

impl<X> Rule<X> {
    told!();

    /// Says at the line, or in the span, what it means.
    pub fn label(mut self, words: impl Into<Text>) -> Self {
        self.layer.label = Some(words.into());
        self
    }
}

/// A mark in a chart whose x is an `X`: its layer, and each item's own x.
#[doc(hidden)]
pub struct Placed<X> {
    pub(super) layer: Layer,
    pub(super) exact: Option<Source<Option<X>>>,
}

/// What `chart!` takes in a chart whose x is an `X`: a mark, a rule, and
/// `Option`s and `Vec`s of them.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no mark of a chart whose x is `{X}`",
    note = "all marks of a chart have the same type of x"
)]
pub trait Marks<X> {
    /// Adds the marks to `chart`.
    #[doc(hidden)]
    fn add_to(self, chart: &mut Vec<Placed<X>>);
}

impl<D: Data, X: Place, Y> Marks<X> for Mark<D, X, Y> {
    fn add_to(self, chart: &mut Vec<Placed<X>>) {
        chart.push(Placed { layer: self.layer, exact: Some(self.exact) });
    }
}

impl<X: Place> Marks<X> for Rule<X> {
    fn add_to(self, chart: &mut Vec<Placed<X>>) {
        chart.push(Placed { layer: self.layer, exact: None });
    }
}

impl<X: Place> Marks<X> for Rule<AnyX> {
    fn add_to(self, chart: &mut Vec<Placed<X>>) {
        chart.push(Placed { layer: self.layer, exact: None });
    }
}

impl<X, M: Marks<X>> Marks<X> for Option<M> {
    fn add_to(self, chart: &mut Vec<Placed<X>>) {
        if let Some(mark) = self {
            mark.add_to(chart);
        }
    }
}

impl<X, M: Marks<X>> Marks<X> for Vec<M> {
    fn add_to(self, chart: &mut Vec<Placed<X>>) {
        for mark in self {
            mark.add_to(chart);
        }
    }
}
