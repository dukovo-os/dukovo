// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chart as an app describes it, and what the widget is given of that:
//! the marks with the app's types gone, and its commands as functions of an
//! item's place in a mark.

use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;

use super::axis::{Axis, Legend};
use super::lane::Source;
use super::mark::{Layer, Marks, Placed};
use super::model::{Scales, Way};
use super::place::{CategoryKey, Place};
use super::scale::Scale;
use super::widget::ChartWidget;
use crate::Text;
use crate::command::{Commands, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::widget::{AnyWidget, BuildCx};

/// A place in a chart that the app holds: a number, or a category.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Held {
    number: f64,
    category: Option<CategoryKey>,
}

impl Held {
    fn of<X: Place>(x: &X) -> Held {
        Held { number: x.number(), category: x.category().map(|category| category.key) }
    }

    /// Its place along `way`; none when the chart has no such category.
    pub(super) fn along(&self, way: &Way) -> Option<f64> {
        match &self.category {
            Some(key) => way.place_of(key),
            None => Some(self.number).filter(|number| number.is_finite()),
        }
    }
}

/// An item of a chart: its mark and its place in the mark's data.
pub(super) type Item = (usize, usize);

/// What makes a command of an item of the chart, or of two for a range;
/// none when the item gave no x.
type Send<T> = Rc<dyn Fn(T) -> Option<Act>>;

/// What the widget draws and sends, with the app's types gone.
#[derive(Clone)]
pub(super) struct ChartKind {
    pub(super) layers: Vec<Layer>,
    pub(super) scales: Scales,
    pub(super) x_axis: Axis,
    pub(super) y_axis: Axis,
    pub(super) y_axis_end: Axis,
    pub(super) legend: Legend,
    pub(super) center: Option<(Text, Text)>,
    pub(super) described: Option<Text>,
    pub(super) compact: bool,
    pub(super) sunken: bool,
    pub(super) selected: Option<Held>,
    pub(super) select: Option<Send<Option<Item>>>,
    pub(super) range: Option<(Held, Held)>,
    pub(super) select_range: Option<Send<Option<(Item, Item)>>>,
    pub(super) activate: Option<Send<Item>>,
    /// The part of x that shows, how the person changes it, and whether a
    /// strip shows it in the whole.
    pub(super) visible: Option<(Held, Held)>,
    pub(super) show: Option<Send<(Item, Item)>>,
    pub(super) overview: bool,
}

impl ElementKind for ChartKind {
    fn name(&self) -> &'static str {
        "chart"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ChartWidget::new(self.clone(), cx.env))
    }
}

/// The x of each item of each mark, as the app gave it.
type Exact<X> = Rc<[Option<Source<Option<X>>>]>;

/// What makes a command of what the person chose.
type Make<T> = Rc<dyn Fn(T) -> Act>;

/// A chart of marks whose x is an `X`, as [`chart!`](crate::chart!) makes
/// it.
#[must_use]
pub struct Chart<C, X> {
    marks: Vec<Placed<X>>,
    scales: Scales,
    x_axis: Axis,
    y_axis: Axis,
    y_axis_end: Axis,
    legend: Legend,
    center: Option<(Text, Text)>,
    described: Option<Text>,
    compact: bool,
    sunken: bool,
    selected: Option<X>,
    select: Option<Make<Option<X>>>,
    range: Option<RangeInclusive<X>>,
    select_range: Option<Make<Option<RangeInclusive<X>>>>,
    activate: Option<Make<X>>,
    visible: Option<RangeInclusive<X>>,
    show: Option<Make<RangeInclusive<X>>>,
    overview: bool,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

impl<C, X: Place> Chart<C, X> {
    /// A chart of no marks yet: `chart!` begins with it.
    #[doc(hidden)]
    #[track_caller]
    pub fn empty() -> Chart<C, X> {
        Chart {
            marks: Vec::new(),
            scales: Scales::default(),
            x_axis: Axis::default(),
            y_axis: Axis::default(),
            y_axis_end: Axis::default(),
            legend: Legend::default(),
            center: None,
            described: None,
            compact: false,
            sunken: false,
            selected: None,
            select: None,
            range: None,
            select_range: None,
            activate: None,
            visible: None,
            show: None,
            overview: false,
            made: MadeAt::here(),
            _commands: PhantomData,
        }
    }

    /// The chart with `marks` over those it has.
    #[doc(hidden)]
    pub fn with(mut self, marks: impl Marks<X>) -> Chart<C, X> {
        marks.add_to(&mut self.marks);
        self
    }

    /// Describes the axis across the chart.
    pub fn x_axis(mut self, axis: Axis) -> Chart<C, X> {
        self.x_axis = axis;
        self
    }

    /// Describes the axis at the left, which the marks' y are read by.
    pub fn y_axis(mut self, axis: Axis) -> Chart<C, X> {
        self.y_axis = axis;
        self
    }

    /// Describes the axis at the right, for marks with `.on_end_axis()`:
    /// another unit over the same time.
    pub fn y_axis_end(mut self, axis: Axis) -> Chart<C, X> {
        self.y_axis_end = axis;
        self
    }

    /// Sets what x runs over, in place of what the data has.
    pub fn x_scale(mut self, scale: Scale) -> Chart<C, X> {
        self.scales.x = Some(scale);
        self
    }

    /// Sets what y runs over, in place of round numbers around the data.
    pub fn y_scale(mut self, scale: Scale) -> Chart<C, X> {
        self.scales.y = Some(scale);
        self
    }

    /// Sets what the axis at the right runs over.
    pub fn y_scale_end(mut self, scale: Scale) -> Chart<C, X> {
        self.scales.y_end = Some(scale);
        self
    }

    /// Says whether the legend shows.
    pub fn legend(mut self, legend: Legend) -> Chart<C, X> {
        self.legend = legend;
        self
    }

    /// Writes `value` in the middle of a ring, with `words` under it: "198",
    /// "GB".
    pub fn center(mut self, value: impl Into<Text>, words: impl Into<Text>) -> Chart<C, X> {
        self.center = Some((value.into(), words.into()));
        self
    }

    /// Says what the chart shows, for the screen reader and for tests. A
    /// chart without it is described from its data.
    pub fn describe(mut self, words: impl Into<Text>) -> Chart<C, X> {
        self.described = Some(words.into());
        self
    }

    /// Draws the marks alone at any size, as a chart in a table's cell is: no
    /// axes, no legend and no readout.
    pub fn compact(mut self) -> Chart<C, X> {
        self.compact = true;
        self
    }

    /// Lies in a field of its own that is darker than what it stands on, with
    /// a line around it: for a small chart in a tile, whose lines would
    /// otherwise float between the tile's words.
    pub fn sunken(mut self) -> Chart<C, X> {
        self.sunken = true;
        self
    }

    /// Shows the item at `x` as chosen, and sends what `make` gives for the x
    /// of the item the person goes to with a press or the arrow keys, and
    /// for `None` when Escape lets it go.
    pub fn selection<G: Commands>(
        mut self,
        x: Option<X>,
        make: impl Fn(Option<X>) -> G + 'static,
    ) -> Chart<C, X>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.selected = x;
        self.select = Some(Rc::new(move |x| Act::new(Rc::new(make(x)), route)));
        self
    }

    /// Shows the items of `range` as chosen, and sends what `make` gives for
    /// the range the person drags across, or extends with Shift and the
    /// arrow keys, and for `None` when Escape lets it go.
    pub fn selection_range<G: Commands>(
        mut self,
        range: Option<RangeInclusive<X>>,
        make: impl Fn(Option<RangeInclusive<X>>) -> G + 'static,
    ) -> Chart<C, X>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.range = range;
        self.select_range = Some(Rc::new(move |range| Act::new(Rc::new(make(range)), route)));
        self
    }

    /// Shows only the part of x in `range`, or all of it for `None`, and
    /// sends what `make` gives for the part that the person goes to: with
    /// the wheel held sideways or with Ctrl, a drag, or `+` and `-`. It goes
    /// from one item's x to another's.
    pub fn x_visible<G: Commands>(
        mut self,
        range: Option<RangeInclusive<X>>,
        make: impl Fn(RangeInclusive<X>) -> G + 'static,
    ) -> Chart<C, X>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.visible = range;
        self.show = Some(Rc::new(move |range| Act::new(Rc::new(make(range)), route)));
        self
    }

    /// Shows all of the data in a strip under the chart, with a frame about
    /// the part of [`Chart::x_visible`] that the person moves and sizes by
    /// its ends. Bars that lie on their side have none.
    pub fn overview(mut self) -> Chart<C, X> {
        self.overview = true;
        self
    }

    /// Sends what `make` gives for the x of an item that the person opens,
    /// with Enter or a double press.
    pub fn on_activate<G: Commands>(mut self, make: impl Fn(X) -> G + 'static) -> Chart<C, X>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.activate = Some(Rc::new(move |x| Act::new(Rc::new(make(x)), route)));
        self
    }
}

/// The app's own x of an item.
fn exact<X: Place>(marks: &Exact<X>, (mark, item): Item) -> Option<X> {
    marks.get(mark)?.as_ref()?.at(item)?
}

impl<C, X: Place> Chart<C, X> {
    /// What the widget is given of the chart.
    pub(super) fn kind(self) -> ChartKind {
        let (layers, marks): (Vec<Layer>, Vec<_>) =
            self.marks.into_iter().map(|placed| (placed.layer, placed.exact)).unzip();
        let marks: Exact<X> = marks.into();
        let select = self.select.map(|make| -> Send<Option<Item>> {
            let marks = Rc::clone(&marks);
            Rc::new(move |item| match item {
                Some(item) => Some(make(Some(exact(&marks, item)?))),
                None => Some(make(None)),
            })
        });
        let select_range = self.select_range.map(|make| -> Send<Option<(Item, Item)>> {
            let marks = Rc::clone(&marks);
            Rc::new(move |items| match items {
                Some((first, last)) => {
                    Some(make(Some(exact(&marks, first)?..=exact(&marks, last)?)))
                }
                None => Some(make(None)),
            })
        });
        let show = self.show.map(|make| -> Send<(Item, Item)> {
            let marks = Rc::clone(&marks);
            Rc::new(move |(first, last)| Some(make(exact(&marks, first)?..=exact(&marks, last)?)))
        });
        let activate = self.activate.map(|make| -> Send<Item> {
            let marks = Rc::clone(&marks);
            Rc::new(move |item| Some(make(exact(&marks, item)?)))
        });
        ChartKind {
            layers,
            scales: self.scales,
            x_axis: self.x_axis,
            y_axis: self.y_axis,
            y_axis_end: self.y_axis_end,
            legend: self.legend,
            center: self.center,
            described: self.described,
            compact: self.compact,
            sunken: self.sunken,
            selected: self.selected.as_ref().map(Held::of),
            select,
            range: self.range.map(|range| (Held::of(range.start()), Held::of(range.end()))),
            select_range,
            activate,
            visible: self.visible.map(|range| (Held::of(range.start()), Held::of(range.end()))),
            show,
            overview: self.overview,
        }
    }
}

impl<C, X: Place> IntoElement<C> for Chart<C, X> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        Element::new(Kind::Widget(Rc::new(self.kind())), Vec::new(), false).made(made)
    }
}
