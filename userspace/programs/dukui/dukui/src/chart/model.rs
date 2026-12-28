// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The model of a chart: its series, what each direction runs over, and
//! what stands on what, made of the marks' lanes (section 13.5 of the
//! design). It knows no pixels and no person, so it is made on any thread
//! and tested without a window.
//!
//! A series is placed *along* one direction and has its value *up* the
//! other. They are x and y, but for bars that lie flat, whose categories
//! are on y.
//!
//! When something is drawn in the wrong place, look here first at the
//! series' `low` and `high`, then at `reduce`, then at the widget's scales.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::lane::{Amounts, Lane, Places, Points, Split};
use super::mark::{Curve, Layer, Shape, Sharing};
use super::place::{Category, CategoryKey, Counts};
use super::reduce::DENSE;
use super::scale::{Scale, Set};
use crate::style::{DataColor, Token};
use crate::{Text, log};

/// How many series have a color of their own.
pub(super) const OWN_COLORS: usize = Token::SERIES as usize;

/// How many steps of a series are in one of its blocks.
const BLOCK: usize = 1_024;

/// What one direction of a chart runs over.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Way {
    pub(super) counts: Counts,
    /// The lowest and the highest value; none when there is no item.
    pub(super) reach: Option<(f64, f64)>,
    /// What the numbers are places among, for categories.
    pub(super) categories: Vec<Category>,
}

impl Way {
    fn hold(&mut self, value: f64) {
        if value.is_finite() {
            let (low, high) = self.reach.unwrap_or((value, value));
            self.reach = Some((low.min(value), high.max(value)));
        }
    }

    /// The place of the category `key`.
    pub(super) fn place_of(&self, key: &CategoryKey) -> Option<f64> {
        let place = self.categories.iter().position(|category| category.key == *key)?;
        Some(place as f64)
    }
}

/// One series: the items of a mark, or those of one key of it.
#[derive(Clone)]
pub(super) struct Series {
    pub(super) shape: Shape,
    pub(super) name: Option<Text>,
    /// Which of the chart's series it is, from 1, for its color, its shape
    /// and its dash; none for the one that all after the eighth are in.
    pub(super) number: Option<usize>,
    pub(super) token: Option<Token>,
    pub(super) curve: Curve,
    pub(super) gap_after: Option<f64>,
    pub(super) on_end: bool,
    /// The mark it comes from; none for the one of all others.
    pub(super) layer: Option<usize>,
    /// Whether it stands on the stacked series before it.
    stacked: bool,
    /// Its place beside the other series' bars, and how many stand there.
    pub(super) slot: (usize, usize),
    points: Arc<Points>,
    /// The item of each step, in the order along; none when the items are
    /// in it as they are.
    order: Option<Vec<u32>>,
    /// The chart's place for each category of the lanes, along and up.
    along_places: Option<Arc<Vec<f64>>>,
    up_places: Option<Arc<Vec<f64>>>,
    /// Whether x is its value and y where it stands.
    flat: bool,
    /// Where each step begins and ends once it stands on the series below.
    stood: Option<Vec<(f64, f64)>>,
    /// The lowest and the highest of each [`BLOCK`] steps, so that how far
    /// a part of a long series reaches is told without reading all of it.
    blocks: Vec<(f64, f64)>,
    /// The first steps with the lowest value and with the highest, which
    /// the summary for the reader tells.
    pub(super) ends: Option<(usize, usize)>,
    pub(super) sizes: Option<Arc<Amounts>>,
    pub(super) shades: Option<Arc<Amounts>>,
    pub(super) colors: Option<Arc<Vec<DataColor>>>,
}

fn placed(places: Option<&Arc<Vec<f64>>>, at: f64) -> f64 {
    match places {
        // A place among the lane's own categories, or NaN, which is 0 here.
        Some(places) if at.is_finite() => places.get(at as usize).copied().unwrap_or(f64::NAN),
        _ => at,
    }
}

impl Series {
    fn along_lane(&self) -> &Places {
        if self.flat { &self.points.y } else { &self.points.x }
    }

    fn up_lane(&self) -> &Places {
        if self.flat { &self.points.x } else { &self.points.y }
    }

    /// How many steps it has.
    pub(super) fn len(&self) -> usize {
        self.order.as_ref().map_or(self.points.x.at.len(), Vec::len)
    }

    /// The item of the mark at `step`.
    pub(super) fn item(&self, step: usize) -> usize {
        self.order.as_ref().map_or(step, |order| order[step] as usize)
    }

    /// Where the item at `step` is, or begins.
    pub(super) fn along(&self, step: usize) -> f64 {
        placed(self.along_places.as_ref(), self.along_lane().at[self.item(step)])
    }

    /// Where it ends, when it spans some of the way.
    pub(super) fn along_end(&self, step: usize) -> Option<f64> {
        let end = self.along_lane().end.as_ref()?;
        Some(placed(self.along_places.as_ref(), end[self.item(step)]))
    }

    /// The item's own value: what it is read as. NaN for no reading.
    pub(super) fn value(&self, step: usize) -> f64 {
        let item = self.item(step);
        placed(self.up_places.as_ref(), self.up_lane().at[item])
    }

    /// The other end of the item's own value, for a range.
    pub(super) fn value_end(&self, step: usize) -> Option<f64> {
        let end = self.up_lane().end.as_ref()?;
        Some(placed(self.up_places.as_ref(), end[self.item(step)]))
    }

    /// From where to where it is drawn up the chart: from zero for a bar and
    /// an area that stand alone.
    pub(super) fn low_high(&self, step: usize) -> (f64, f64) {
        if let Some(stood) = &self.stood {
            return stood[step];
        }
        let value = self.value(step);
        match self.value_end(step) {
            Some(end) => (value.min(end), value.max(end)),
            _ if self.fills() && !value.is_nan() => (0.0, value),
            _ => (value, value),
        }
    }

    /// Where its items are and their values, when they are drawn as they
    /// were given, which is the quickest to go through.
    pub(super) fn plain(&self) -> Option<(&[f64], &[f64])> {
        let as_given = self.order.is_none()
            && self.stood.is_none()
            && self.along_places.is_none()
            && self.up_places.is_none();
        (as_given && self.up_lane().end.is_none())
            .then(|| (self.along_lane().at.as_slice(), self.up_lane().at.as_slice()))
    }

    /// Whether it fills what is under it down to zero.
    pub(super) fn fills(&self) -> bool {
        matches!(self.shape, Shape::Bar | Shape::Area)
    }

    /// Whether it stands on the stacked series before it.
    pub(super) fn stands(&self) -> bool {
        self.stacked
    }

    /// Whether it has a value at `step`.
    pub(super) fn reads(&self, step: usize) -> bool {
        !self.value(step).is_nan()
    }

    /// Reads what each block reaches, and which steps have the least and the
    /// greatest value.
    fn read_blocks(&mut self) {
        // One pass over the items, which there may be a million of.
        let len = self.len();
        let mut blocks = Vec::with_capacity(len.div_ceil(BLOCK));
        let (mut least, mut most) = ((0, f64::NAN), (0, f64::NAN));
        let plain = self.plain().map(|(_, value)| value);
        for from in (0..len).step_by(BLOCK) {
            let (mut low, mut high) = (f64::NAN, f64::NAN);
            for step in from..(from + BLOCK).min(len) {
                let value = plain.map_or_else(|| self.value(step), |plain| plain[step]);
                if value.is_nan() {
                    continue;
                }
                if value < least.1 || least.1.is_nan() {
                    least = (step, value);
                }
                if value > most.1 || most.1.is_nan() {
                    most = (step, value);
                }
                // What hangs below zero ends lower than it begins.
                let (one, other) =
                    if plain.is_some() { (value, value) } else { self.low_high(step) };
                (low, high) = (low.min(one).min(other), high.max(one).max(other));
            }
            if plain.is_some() && self.fills() && !low.is_nan() {
                (low, high) = (low.min(0.0), high.max(0.0));
            }
            blocks.push((low, high));
        }
        self.blocks = blocks;
        self.ends = (!least.1.is_nan()).then_some((least.0, most.0));
    }

    /// The lowest and the highest that `steps` are drawn from and to.
    fn low_high_of(&self, steps: Range<usize>) -> Option<(f64, f64)> {
        let mut way = Way::default();
        let mut hold = |(low, high): (f64, f64)| {
            way.hold(low);
            way.hold(high);
        };
        let (first, last) = (steps.start.div_ceil(BLOCK), steps.end / BLOCK);
        if first >= last {
            steps.for_each(|step| hold(self.low_high(step)));
            return way.reach;
        }
        (steps.start..first * BLOCK).for_each(|step| hold(self.low_high(step)));
        self.blocks[first..last].iter().for_each(|block| hold(*block));
        (last * BLOCK..steps.end).for_each(|step| hold(self.low_high(step)));
        way.reach
    }

    /// The first step at `along` or after it.
    pub(super) fn first_from(&self, along: f64) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = usize::midpoint(low, high);
            if self.along(middle) < along { low = middle + 1 } else { high = middle }
        }
        low
    }

    /// The step nearest to `along`.
    pub(super) fn nearest(&self, along: f64) -> Option<usize> {
        let after = self.first_from(along);
        let before = after.checked_sub(1);
        let after = (after < self.len()).then_some(after);
        match (before, after) {
            (Some(before), Some(after)) => {
                let nearer = along - self.along(before) < self.along(after) - along;
                Some(if nearer { before } else { after })
            }
            (before, after) => before.or(after),
        }
    }

    /// The step at `along` itself.
    pub(super) fn at(&self, along: f64) -> Option<usize> {
        let step = self.first_from(along);
        (step < self.len() && self.along(step) == along).then_some(step)
    }

    /// Puts the steps in the order along, and leaves out what has no place.
    fn sort(&mut self) {
        // One that is not a number is in no order with any other.
        let len = self.len();
        let sorted = match self.plain() {
            Some((along, _)) => along.is_sorted(),
            None => (0..len).map(|step| self.along(step)).is_sorted(),
        };
        if sorted && (len != 1 || !self.along(0).is_nan()) {
            return;
        }
        // A list of 2^32 items has no room in memory, so the casts hold.
        let mut order: Vec<u32> = match self.order.take() {
            Some(order) => order,
            None => (0..self.points.x.at.len() as u32).collect(),
        };
        let lane =
            |item: u32| placed(self.along_places.as_ref(), self.along_lane().at[item as usize]);
        order.retain(|item| !lane(*item).is_nan());
        order.sort_by(|one, other| lane(*one).total_cmp(&lane(*other)));
        self.order = Some(order);
    }
}

/// A line or a shaded span at a value.
#[derive(Clone, Debug)]
pub(super) struct Ruled {
    /// Whether it is at an x.
    pub(super) across: bool,
    pub(super) at: f64,
    pub(super) end: Option<f64>,
    pub(super) words: Option<Text>,
    pub(super) token: Option<Token>,
    pub(super) on_end: bool,
}

/// A slice of a ring.
#[derive(Clone, Debug)]
pub(super) struct Slice {
    /// The mark it is of, and its item; none for the one that all after the
    /// seventh are in.
    pub(super) item: Option<(usize, usize)>,
    pub(super) name: Text,
    /// Its place among the categories of x, or its number.
    pub(super) along: f64,
    pub(super) value: f64,
    /// Where it begins and how far it goes, of a whole turn from the top.
    pub(super) start: f64,
    pub(super) sweep: f64,
    /// Which ring it is on, from the innermost.
    pub(super) level: usize,
    /// Its color, as a series' number; none for the others.
    pub(super) number: Option<usize>,
    pub(super) color: Option<DataColor>,
}

/// What a chart is drawn from.
#[derive(Clone, Default)]
pub(super) struct Model {
    pub(super) along: Way,
    pub(super) up: Way,
    /// What the axis at the end runs over.
    pub(super) up_end: Way,
    /// Whether the bars lie flat, so that *along* is y.
    pub(super) flat: bool,
    pub(super) series: Vec<Series>,
    pub(super) rules: Vec<Ruled>,
    pub(super) slices: Vec<Slice>,
    /// The part of a pie's radius that is empty.
    pub(super) inner: f64,
    /// The least room between two places along, for how wide a bar is.
    pub(super) step: f64,
    /// The least and the greatest amount that squares are shaded by.
    pub(super) shades: Option<(f64, f64)>,
    /// The greatest amount that points are sized by.
    pub(super) largest: f64,
}

/// The categories of `lists` once each: first those that `scale` puts in an
/// order, then the choices of a type in its order, then words as they came.
fn merged<'a>(scale: Option<&Scale>, lists: impl Iterator<Item = &'a [Category]>) -> Vec<Category> {
    let mut all: Vec<Category> = match scale {
        Some(Scale(Set::Categories(order))) => order.clone(),
        _ => Vec::new(),
    };
    let set = all.len();
    let mut known: HashMap<CategoryKey, ()> =
        all.iter().map(|category| (category.key.clone(), ())).collect();
    for category in lists.flatten() {
        if known.insert(category.key.clone(), ()).is_none() {
            all.push(category.clone());
        }
    }
    all[set..].sort_by_key(|category| match &category.key {
        CategoryKey::Choice(place) => (0, *place),
        // The sort keeps the order of what is alike.
        CategoryKey::Words(_) => (1, 0),
    });
    all
}

/// The place in `all` of each of `list`; none when they are the same.
fn places(list: &[Category], all: &[Category]) -> Option<Arc<Vec<f64>>> {
    if list.len() == all.len() && list.iter().zip(all).all(|(one, other)| one.key == other.key) {
        return None;
    }
    let of: HashMap<&CategoryKey, usize> =
        all.iter().enumerate().map(|(place, category)| (&category.key, place)).collect();
    // `all` was made of every list, so each is in it.
    Some(Arc::new(list.iter().map(|category| of[&category.key] as f64).collect()))
}

/// The scales an app set.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Scales {
    pub(super) x: Option<Scale>,
    pub(super) y: Option<Scale>,
    pub(super) y_end: Option<Scale>,
}

/// The marks being made into a model.
struct Making<'a> {
    layers: &'a [Layer],
    model: Model,
}

impl Model {
    /// The number of the series of another mark before `index` that has its
    /// name.
    fn same_before(&self, index: usize) -> Option<usize> {
        let (before, series) = (self.series.get(..index)?, self.series.get(index)?);
        let name = series.name.as_ref()?;
        let same = |one: &&Series| one.name.as_ref() == Some(name) && one.layer != series.layer;
        before.iter().find(same)?.number
    }

    /// The places of the series that a legend has: those with a name, and
    /// one of those that share it.
    pub(super) fn in_legend(&self) -> Vec<usize> {
        let is_named = |index: &usize| self.series[*index].name.is_some();
        let all = (0..self.series.len()).filter(is_named);
        all.filter(|index| self.same_before(*index).is_none()).collect()
    }

    /// The model of `layers`, whose lanes are gathered on the way.
    pub(super) fn new(layers: &[Layer], scales: &Scales) -> Model {
        let mut making = Making { layers, model: Model::default() };
        making.read_ways(scales);
        for (index, layer) in layers.iter().enumerate() {
            match layer.shape {
                Shape::Sector => making.add_slices(index, layer),
                Shape::RuleX | Shape::RuleY | Shape::BandX | Shape::BandY => {
                    making.add_rule(layer);
                }
                _ => making.add_series(index, layer),
            }
        }
        making.number();
        making.stand();
        making.reach(scales);
        making.model
    }

    /// Tells the developer of data that is not drawn as they may expect.
    pub(super) fn warn(&self) {
        let last = self.series.iter().filter_map(|series| series.number).max().unwrap_or(0);
        if last > OWN_COLORS {
            log::debug(format_args!(
                "a chart has {last} series, and only {OWN_COLORS} have a color of their own: \
                 stack them, which puts the others into one, or show fewer"
            ));
        }
        let dense = |series: &&Series| series.shape == Shape::Point && series.len() > DENSE;
        if let Some(series) = self.series.iter().find(dense) {
            log::debug(format_args!(
                "a chart draws the {} points of a series as a density: more than {DENSE} have \
                 no room beside one another",
                series.len()
            ));
        }
    }

    /// Whether it has nothing to draw.
    pub(super) fn is_empty(&self) -> bool {
        self.slices.is_empty() && self.series.iter().all(|series| series.len() == 0)
    }

    /// The way that `series` has its values in.
    pub(super) fn up_of(&self, on_end: bool) -> &Way {
        if on_end { &self.up_end } else { &self.up }
    }

    /// How far the values reach of what is between `from` and `to` along,
    /// with the lines at a value, which are to be seen from everywhere.
    pub(super) fn reach_between(&self, from: f64, to: f64, on_end: bool) -> Option<(f64, f64)> {
        let mut way = Way::default();
        for series in self.series.iter().filter(|series| series.on_end == on_end) {
            let first = series.first_from(from);
            let mut last = series.first_from(to);
            while last < series.len() && series.along(last) == to {
                last += 1;
            }
            if let Some((low, high)) = series.low_high_of(first..last) {
                way.hold(low);
                way.hold(high);
            }
        }
        let lines = self.rules.iter().filter(|rule| rule.end.is_none() && rule.on_end == on_end);
        for rule in lines.filter(|rule| rule.across == self.flat) {
            way.hold(rule.at);
        }
        way.reach
    }

    /// The nearest place along to `along` at which a series has an item.
    pub(super) fn nearest(&self, along: f64) -> Option<f64> {
        self.series
            .iter()
            .filter_map(|series| series.nearest(along).map(|step| series.along(step)))
            .min_by(|one, other| (one - along).abs().total_cmp(&(other - along).abs()))
    }

    /// The next place along after `along`, or before it.
    pub(super) fn next(&self, along: f64, forward: bool) -> Option<f64> {
        let places = self.series.iter().filter_map(|series| {
            let step = if forward {
                let same = series.first_from(along);
                (same..series.len()).find(|step| series.along(*step) > along)?
            } else {
                series.first_from(along).checked_sub(1)?
            };
            Some(series.along(step))
        });
        if forward { places.min_by(f64::total_cmp) } else { places.max_by(f64::total_cmp) }
    }

    /// The first place along that an item has, and the last.
    pub(super) fn ends(&self) -> Option<(f64, f64)> {
        let full = self.series.iter().filter(|series| series.len() > 0);
        full.map(|series| (series.along(0), series.along(series.len() - 1)))
            .reduce(|one, other| (one.0.min(other.0), one.1.max(other.1)))
    }
}

impl Making<'_> {
    /// What each direction counts, and the categories of all marks together.
    fn read_ways(&mut self, scales: &Scales) {
        let points: Vec<(&Layer, Arc<Points>)> =
            self.layers.iter().map(|layer| (layer, layer.points.read())).collect();
        let drawn = |layer: &Layer| {
            !matches!(layer.shape, Shape::RuleX | Shape::RuleY | Shape::BandX | Shape::BandY)
        };
        self.model.flat = points.iter().any(|(layer, points)| {
            layer.shape == Shape::Bar
                && points.y.counts == Counts::Categories
                && points.x.counts != Counts::Categories
        });
        let has = |layer: &Layer, across: bool| match layer.shape {
            Shape::RuleX | Shape::BandX => across,
            Shape::RuleY | Shape::BandY => !across,
            // The values of slices are on no axis.
            Shape::Sector => across,
            _ => true,
        };
        let way = |across: bool, on_end: bool, scale: Option<&Scale>| {
            let mine = || {
                points
                    .iter()
                    .filter(|(layer, _)| has(layer, across) && (across || layer.end_axis == on_end))
                    .map(|(layer, points)| (*layer, if across { &points.x } else { &points.y }))
            };
            // The marks say what it counts; a rule alone does when none is.
            let mut counts = mine()
                .find(|(layer, _)| drawn(layer))
                .or_else(|| mine().next())
                .map_or(Counts::Numbers, |(_, places)| places.counts);
            // One mark of parts among whole things has parts on their axis.
            if counts == Counts::Whole && mine().any(|(_, places)| places.counts == Counts::Numbers)
            {
                counts = Counts::Numbers;
            }
            let lists = mine().map(|(_, places)| places.categories.as_slice());
            Way { counts, reach: None, categories: merged(scale, lists) }
        };
        let across = way(true, false, scales.x.as_ref());
        let upward = way(false, false, scales.y.as_ref());
        self.model.up_end = way(false, true, scales.y_end.as_ref());
        (self.model.along, self.model.up) =
            if self.model.flat { (upward, across) } else { (across, upward) };
    }

    fn add_rule(&mut self, layer: &Layer) {
        let points = layer.points.read();
        let across = matches!(layer.shape, Shape::RuleX | Shape::BandX);
        let lane = if across { &points.x } else { &points.y };
        let way = if across == self.model.flat {
            self.model.up_of(layer.end_axis && !across)
        } else {
            &self.model.along
        };
        let places = places(&lane.categories, &way.categories);
        let at = lane.at.first().map(|at| placed(places.as_ref(), *at));
        let end = lane.end.as_ref().and_then(|end| end.first());
        let Some(at) = at.filter(|at| !at.is_nan()) else { return };
        self.model.rules.push(Ruled {
            across,
            at,
            end: end.map(|end| placed(places.as_ref(), *end)),
            words: layer.label.clone(),
            token: layer.token,
            on_end: layer.end_axis,
        });
    }

    fn add_series(&mut self, index: usize, layer: &Layer) {
        let points = layer.points.read();
        let flat = self.model.flat;
        let (along, up) = if flat { (&points.y, &points.x) } else { (&points.x, &points.y) };
        let along_places = places(&along.categories, &self.model.along.categories);
        let up_places = places(&up.categories, &self.model.up_of(layer.end_axis).categories);
        let whole = Series {
            shape: layer.shape,
            name: layer.name.clone(),
            number: None,
            token: layer.token,
            curve: layer.curve,
            gap_after: layer.gap_after,
            on_end: layer.end_axis,
            layer: Some(index),
            stacked: layer.sharing == Sharing::Stacked,
            slot: (0, 1),
            points,
            order: None,
            along_places,
            up_places,
            flat,
            stood: None,
            blocks: Vec::new(),
            ends: None,
            sizes: layer.size.as_ref().map(Lane::read),
            shades: layer.shade.as_ref().map(Lane::read),
            colors: layer.colors.as_ref().map(Lane::read),
        };
        let Some(split) = &layer.split else {
            let mut whole = whole;
            whole.sort();
            self.model.series.push(whole);
            return;
        };
        let split: Arc<Split> = split.read();
        let mut orders = vec![Vec::new(); split.series.len()];
        for (item, of) in split.of.iter().enumerate() {
            // A list of 2^32 items has no room in memory.
            orders[*of as usize].push(item as u32);
        }
        for (key, order) in split.series.iter().zip(orders) {
            let mut series =
                Series { name: Some(key.words.clone()), order: Some(order), ..whole.clone() };
            series.sort();
            self.model.series.push(series);
        }
    }

    /// Gives the series their numbers, and puts the stacked ones after the
    /// eighth together. A mark with the name of one before it has that one's:
    /// the points on a line are in its color and leave it without a dash.
    fn number(&mut self) {
        let mut number = 0;
        let mut beyond = Vec::new();
        for index in 0..self.model.series.len() {
            if let Some(same) = self.model.same_before(index) {
                self.model.series[index].number = Some(same);
                continue;
            }
            number += 1;
            self.model.series[index].number = Some(number);
            // The eighth stays itself when it is the last.
            if number > OWN_COLORS && self.model.series[index].stacked {
                beyond.push(index);
            }
        }
        let [first, rest @ ..] = beyond.as_slice() else { return };
        let mut sums: Vec<(f64, f64)> = Vec::new();
        for index in &beyond {
            let series = &self.model.series[*index];
            let steps = (0..series.len()).filter(|step| series.reads(*step));
            sums.extend(steps.map(|step| (series.along(step), series.value(step))));
        }
        sums.sort_by(|one, other| one.0.total_cmp(&other.0));
        sums.dedup_by(|next, kept| {
            let same = next.0 == kept.0;
            if same {
                kept.1 += next.1;
            }
            same
        });
        let (at, value): (Vec<f64>, Vec<f64>) = sums.into_iter().unzip();
        let lane = |counts, at| Places { counts, at, ..Places::default() };
        let along = lane(self.model.along.counts, at);
        let up = lane(self.model.up.counts, value);
        let points =
            if self.model.flat { Points { x: up, y: along } } else { Points { x: along, y: up } };
        let others = &mut self.model.series[*first];
        others.name = Some(Text::message("dukui-chart-other"));
        (others.number, others.layer) = (None, None);
        others.points = Arc::new(points);
        (others.order, others.along_places, others.up_places) = (None, None, None);
        (others.sizes, others.shades, others.colors) = (None, None, None);
        for index in rest.iter().rev() {
            self.model.series.remove(*index);
        }
    }

    /// Stands the stacked series on one another, and the bars of the others
    /// side by side.
    fn stand(&mut self) {
        // What is under the next series at each place, over zero and below.
        type Under = HashMap<u64, (f64, f64)>;
        let mut under: HashMap<(Shape, bool), Under> = HashMap::new();
        let mut slots: Vec<usize> = Vec::new();
        let mut stack_slot = None;
        for index in 0..self.model.series.len() {
            let series = &mut self.model.series[index];
            if series.stacked {
                let under = under.entry((series.shape, series.on_end)).or_default();
                let mut stood = Vec::with_capacity(series.len());
                for step in 0..series.len() {
                    let value = series.value(step);
                    if value.is_nan() {
                        stood.push((f64::NAN, f64::NAN));
                        continue;
                    }
                    let (over, below) =
                        under.entry(series.along(step).to_bits()).or_insert((0.0, 0.0));
                    let on = if value < 0.0 { below } else { over };
                    stood.push((*on, *on + value));
                    *on += value;
                }
                series.stood = Some(stood);
            }
            if series.shape == Shape::Bar {
                if series.stacked {
                    // One stack is one bar beside the others.
                    let slot = *stack_slot.get_or_insert(slots.len());
                    series.slot.0 = slot;
                    if slot == slots.len() {
                        slots.push(index);
                    }
                } else {
                    series.slot.0 = slots.len();
                    slots.push(index);
                }
            }
        }
        for series in &mut self.model.series {
            series.slot.1 = slots.len().max(1);
        }
    }

    /// How far each direction reaches, and how near two bars stand.
    fn reach(&mut self, scales: &Scales) {
        let model = &mut self.model;
        for series in &mut model.series {
            series.read_blocks();
        }
        let mut step = f64::INFINITY;
        for series in &model.series {
            let up = if series.on_end { &mut model.up_end } else { &mut model.up };
            let scale = if series.on_end { &scales.y_end } else { &scales.y };
            let powers = matches!(scale, Some(Scale(Set::Log(..))));
            let wide = matches!(series.shape, Shape::Bar | Shape::Rect);
            if wide {
                let mut before = f64::NAN;
                for along in (0..series.len()).map(|at| series.along(at)) {
                    if along > before {
                        step = step.min(along - before);
                    }
                    before = along;
                }
            }
            if powers {
                for (low, high) in (0..series.len()).map(|at| series.low_high(at)) {
                    if low > 0.0 {
                        up.hold(low);
                    }
                    up.hold(high);
                }
            } else {
                for (low, high) in &series.blocks {
                    up.hold(*low);
                    up.hold(*high);
                }
            }
            // Its steps are in order, so the first and the last reach
            // furthest, but where they end is up to each.
            if series.len() > 0 {
                model.along.hold(series.along(0));
                model.along.hold(series.along(series.len() - 1));
                for at in 0..series.len() {
                    match series.along_end(at) {
                        Some(end) => model.along.hold(end),
                        None => break,
                    }
                }
            }
            let amounts = |lane: &Option<Arc<Amounts>>| {
                lane.iter()
                    .flat_map(|lane| lane.0.iter().copied().filter(|amount| !amount.is_nan()))
                    .fold(None, |reach: Option<(f64, f64)>, amount| {
                        let (low, high) = reach.unwrap_or((amount, amount));
                        Some((low.min(amount), high.max(amount)))
                    })
            };
            if let Some((low, high)) = amounts(&series.shades) {
                let (least, most) = model.shades.unwrap_or((low, high));
                model.shades = Some((least.min(low), most.max(high)));
            }
            if let Some((_, high)) = amounts(&series.sizes) {
                model.largest = model.largest.max(high);
            }
        }
        model.step = if step.is_finite() { step } else { 1.0 };
        for rule in &model.rules {
            // A shaded span is drawn as far as the chart goes.
            if rule.end.is_none() {
                match (rule.across != model.flat, rule.on_end) {
                    (true, _) => model.along.hold(rule.at),
                    (false, true) => model.up_end.hold(rule.at),
                    (false, false) => model.up.hold(rule.at),
                }
            }
        }
    }

    /// The slices of a pie, each level within the one before it.
    fn add_slices(&mut self, index: usize, layer: &Layer) {
        let points = layer.points.read();
        let places = places(&points.x.categories, &self.model.along.categories);
        let levels = layer.level.as_ref().map(Lane::read);
        let colors = layer.colors.as_ref().map(Lane::read);
        let level_of =
            |item: usize| levels.as_ref().map_or(0, |levels| levels.0[item].max(0.0) as usize);
        // What is negative or was not read has no slice.
        let value_of = |item: usize| points.y.at[item].max(0.0);
        let count = points.y.at.len();
        let total: f64 = (0..count).filter(|item| level_of(*item) == 0).map(value_of).sum();
        if total <= 0.0 {
            return;
        }
        self.model.inner = layer.inner;
        // The start of the next slice on each ring, and its color.
        let mut next: Vec<(f64, Option<usize>)> = vec![(0.0, None)];
        let mut number = 0;
        let mut others: Option<Slice> = None;
        let own = (0..count).filter(|item| level_of(*item) == 0 && value_of(*item) > 0.0).count();
        for item in 0..count {
            let level = level_of(item).min(next.len() - 1);
            let value = value_of(item);
            if value == 0.0 {
                continue;
            }
            next.truncate(level + 1);
            let (start, within) = next[level];
            let name = match points.x.categories.get(points.x.at[item].max(0.0) as usize) {
                Some(category) => category.words.clone(),
                None => super::ticks::number(points.x.at[item]),
            };
            let own_color = if level == 0 {
                number += 1;
                // The eighth has its own color when it is the last.
                (number <= OWN_COLORS && (number < OWN_COLORS || own <= OWN_COLORS))
                    .then_some(number)
            } else {
                within
            };
            let sweep = value / total;
            next[level].0 = start + sweep;
            next.push((start, own_color));
            let slice = Slice {
                item: Some((index, item)),
                name,
                along: placed(places.as_ref(), points.x.at[item]),
                value,
                start,
                sweep,
                level,
                number: own_color,
                color: colors.as_ref().map(|colors| colors[item]),
            };
            if own_color.is_none() && level == 0 && levels.is_none() && colors.is_none() {
                match &mut others {
                    Some(others) => {
                        others.sweep += sweep;
                        others.value += value;
                    }
                    None => {
                        let name = Text::message("dukui-chart-other");
                        others = Some(Slice { item: None, name, ..slice });
                    }
                }
                continue;
            }
            self.model.slices.push(slice);
        }
        self.model.slices.extend(others);
    }
}
