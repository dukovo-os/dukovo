// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Children in a line, down or along the reading direction: `col!`,
//! `row!`, `button_row!` and `split!` (sections 11.2 and 11.3 of the
//! design).
//!
//! In the common case each child is measured once: the children that do
//! not fill take their own length, and those that fill share what is
//! left. When the children's smallest lengths add up to more than the
//! line has, it gives way in the design's order: children that may shorten
//! (text that wraps, then ends with an ellipsis) are asked again with less
//! room, those that fill shrink toward their smallest length, and the
//! other `Shrink` children are clipped from the end. `.shrink_priority(n)`
//! orders each step: a child with a higher number keeps its length longer.
//! No child is measured under more than two sets of constraints, so a line
//! inside a line stays one pass.

use crate::layout::{Align, Point, Size};
use crate::modifiers::Modifiers;
use crate::widget::{Constraints, LayoutCx, Length};

/// How far a sum of lengths may pass the room before it counts as too
/// much: the rounding of floating-point sums.
pub(super) const SLACK: f64 = 1e-6;

/// The axis a line runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    /// Along the reading direction.
    Across,
    /// Down.
    Down,
}

impl Axis {
    fn main(self, size: Size) -> f64 {
        match self {
            Axis::Across => size.width,
            Axis::Down => size.height,
        }
    }

    fn cross(self, size: Size) -> f64 {
        match self {
            Axis::Across => size.height,
            Axis::Down => size.width,
        }
    }

    fn size(self, main: f64, cross: f64) -> Size {
        match self {
            Axis::Across => Size::new(main, cross),
            Axis::Down => Size::new(cross, main),
        }
    }

    fn point(self, main: f64, cross: f64) -> Point {
        match self {
            Axis::Across => Point::new(main, cross),
            Axis::Down => Point::new(cross, main),
        }
    }

    fn length(self, modifiers: &Modifiers) -> Length {
        match self {
            Axis::Across => modifiers.width,
            Axis::Down => modifiers.height,
        }
    }

    fn cross_length(self, modifiers: &Modifiers) -> Length {
        match self {
            Axis::Across => modifiers.height,
            Axis::Down => modifiers.width,
        }
    }

    fn least(self, modifiers: &Modifiers) -> f64 {
        match self {
            Axis::Across => modifiers.min_width,
            Axis::Down => modifiers.min_height,
        }
        .unwrap_or(0.0)
    }

    fn room(self, main: (f64, f64), cross: (f64, f64)) -> Constraints {
        Constraints { min: self.size(main.0, cross.0), max: self.size(main.1, cross.1) }
    }
}

/// How a line arranges its children.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    pub(crate) axis: Axis,
    /// The gap between neighbors.
    pub(crate) gap: f64,
    /// Where children sit across the line, unless they say.
    pub(crate) align: Align,
    /// Whether the children are packed at the line's end, as buttons are.
    pub(crate) at_end: bool,
    /// Whether the children are placed last first.
    pub(crate) reversed: bool,
    /// Whether children of their own length fill, as a split's panes do.
    pub(crate) fills: bool,
}

/// One child as the line sees it.
#[derive(Clone, Copy, Debug)]
struct Item {
    /// Whether it stands for nothing: it takes no gap and no share.
    nothing: bool,
    /// Its shares of what is left over, when it fills a line with an end.
    shares: Option<u32>,
    /// Its smallest length from its own modifiers, when it fills.
    least: f64,
    fixed: bool,
    align: Align,
    /// Whether it takes the line's whole cross length.
    stretch: bool,
    /// Whether its own cross length fills, so its natural cross length is
    /// the room's and says nothing of the line's.
    fills_across: bool,
    priority: i32,
    reflows: bool,
    /// Its length along the line, its cross length, and the length it
    /// wanted along the line, which may pass what it has.
    main: f64,
    cross: f64,
    need: f64,
    /// The constraints of its last measure here, and how many measures.
    room: Constraints,
    measures: u8,
    /// Whether the line clips it shorter than it chose.
    clipped: bool,
}

impl Item {
    fn new(cx: &LayoutCx<'_>, index: usize, line: &Line, bounded: bool) -> Item {
        let modifiers = cx.child(index);
        let nothing = cx.is_nothing(index);
        let fills_across = line.axis.cross_length(modifiers).shares().is_some();
        let align = modifiers.align_self.unwrap_or(line.align);
        let length = match line.axis.length(modifiers) {
            Length::Shrink if line.fills && !nothing => Length::Fill,
            length => length,
        };
        Item {
            nothing,
            shares: length.shares().filter(|_| bounded),
            least: line.axis.least(modifiers),
            fixed: matches!(length, Length::Fixed(_)),
            align,
            stretch: align == Align::Stretch || fills_across,
            fills_across,
            priority: modifiers.shrink_priority,
            reflows: modifiers.reflows,
            main: 0.0,
            cross: 0.0,
            need: 0.0,
            room: Constraints::unbounded(),
            measures: 0,
            clipped: false,
        }
    }
}

/// Lays a line's children out within `room` and returns the line's size.
pub(crate) fn lay_out(cx: &mut LayoutCx<'_>, room: Constraints, line: &Line) -> Size {
    let count = cx.len();
    if count == 0 {
        return room.grow(Size::default());
    }
    let axis = line.axis;
    let avail = axis.main(room.max);
    let bounded = avail.is_finite();
    let items: Vec<Item> = (0..count).map(|index| Item::new(cx, index, line, bounded)).collect();
    let shown = items.iter().filter(|item| !item.nothing).count();
    let mut sizing = Sizing {
        axis,
        avail,
        gaps: line.gap * shown.saturating_sub(1) as f64,
        cross_max: axis.cross(room.max),
        cross_tight: axis.cross(room.min) >= axis.cross(room.max)
            && axis.cross(room.max).is_finite(),
        items,
    };
    for index in 0..count {
        if sizing.items[index].shares.is_none() {
            let natural = sizing.natural_room(index);
            sizing.measure(cx, index, natural);
        }
    }
    sizing.share_out(cx);
    let deficit = sizing.deficit();
    if bounded && deficit > SLACK {
        sizing.shorten(cx, deficit);
        sizing.share_out(cx);
        let deficit = sizing.deficit();
        sizing.clip(deficit);
    }
    let cross = sizing.stretch(cx, axis.cross(room.min));
    room.grow(place(cx, &sizing, line, cross))
}

/// The line's children while their lengths are worked out.
struct Sizing {
    axis: Axis,
    avail: f64,
    gaps: f64,
    cross_max: f64,
    cross_tight: bool,
    items: Vec<Item>,
}

impl Sizing {
    /// The cross room a child is measured in before the line's cross
    /// length is known.
    fn cross_room(&self, index: usize) -> (f64, f64) {
        if self.items[index].stretch && self.cross_tight {
            (self.cross_max, self.cross_max)
        } else {
            (0.0, self.cross_max)
        }
    }

    /// The room a child that does not fill takes its own length in.
    fn natural_room(&self, index: usize) -> Constraints {
        self.axis.room((0.0, self.avail), self.cross_room(index))
    }

    fn measure(&mut self, cx: &mut LayoutCx<'_>, index: usize, room: Constraints) {
        let measure = cx.measure_full(index, room);
        let item = &mut self.items[index];
        if item.measures == 0 || item.room != room {
            item.measures += 1;
        }
        item.room = room;
        item.main = self.axis.main(measure.size);
        item.cross = self.axis.cross(measure.size);
        item.need = self.axis.main(measure.wanted).max(item.main);
    }

    /// What the children need along the line past what it has.
    fn deficit(&self) -> f64 {
        self.items.iter().map(|item| item.need).sum::<f64>() + self.gaps - self.avail
    }

    /// Gives the children that fill their shares of the room left over,
    /// each at least its smallest length, measuring those whose share
    /// changed.
    fn share_out(&mut self, cx: &mut LayoutCx<'_>) {
        let filling: Vec<usize> =
            (0..self.items.len()).filter(|&i| self.items[i].shares.is_some()).collect();
        if filling.is_empty() {
            return;
        }
        let taken: f64 =
            self.items.iter().filter(|item| item.shares.is_none()).map(|item| item.main).sum();
        let left = (self.avail - taken - self.gaps).max(0.0);
        let lengths = shares(&filling.iter().map(|&i| self.items[i]).collect::<Vec<_>>(), left);
        for (&index, length) in filling.iter().zip(lengths) {
            let room = self.axis.room((length, length), self.cross_room(index));
            let item = &self.items[index];
            if item.measures == 0 || (item.room != room && item.measures < 2) {
                self.measure(cx, index, room);
            }
        }
    }

    /// Asks the children that may shorten for less room, lowest priority
    /// first, until the line fits. Of one priority those that wrap into
    /// rows are asked first: one gives up more than its part as a rule, and
    /// that room stays with the others.
    fn shorten(&mut self, cx: &mut LayoutCx<'_>, mut deficit: f64) {
        for level in priorities(&self.items) {
            let at_level: Vec<usize> = (0..self.items.len())
                .filter(|&i| {
                    let item = &self.items[i];
                    item.priority == level
                        && item.shares.is_none()
                        && !item.fixed
                        && item.need > 0.0
                })
                .collect();
            let total: f64 = at_level.iter().map(|&i| self.items[i].need).sum();
            if total <= 0.0 {
                continue;
            }
            let (rows, others): (Vec<usize>, Vec<usize>) =
                at_level.into_iter().partition(|&i| self.items[i].reflows);
            let cut = deficit.min(total);
            let mut theirs = 0.0;
            for index in rows {
                theirs += self.items[index].need;
                deficit -= self.shorten_one(cx, index, cut * self.items[index].need / total);
            }
            let (cut, total) = (deficit.min(total - theirs).max(0.0), total - theirs);
            for index in others {
                deficit -= self.shorten_one(cx, index, cut * self.items[index].need / total);
            }
            if deficit <= SLACK {
                return;
            }
        }
    }

    /// Asks child `index` to give up `cut` along the line, and returns
    /// what it gave up.
    fn shorten_one(&mut self, cx: &mut LayoutCx<'_>, index: usize, cut: f64) -> f64 {
        let before = self.items[index];
        let target = (before.need - cut).max(0.0);
        let (low, _) = self.cross_room(index);
        let room = self.axis.room((0.0, target), (low, self.cross_max));
        self.measure(cx, index, room);
        let after = self.items[index];
        if after.need <= target + SLACK {
            return before.need - after.main;
        }
        if after.need < before.need {
            // It shortens, but not as far: it keeps the target and is
            // clipped inside, as its own line clips its end.
            self.items[index].need = target;
            return before.need - target;
        }
        // It cannot shorten: it keeps its own length.
        self.measure(cx, index, before.room);
        self.items[index].measures = before.measures.max(1) + 1;
        0.0
    }

    /// Clips `Shrink` children from the end, lowest priority first, until
    /// the line fits or none is left to clip. A clipped child keeps the
    /// arrangement it chose and is placed shorter, so it is not measured
    /// again.
    fn clip(&mut self, mut deficit: f64) {
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        order.sort_by_key(|&i| (self.items[i].priority, std::cmp::Reverse(i)));
        for index in order {
            if deficit <= SLACK {
                return;
            }
            let item = &mut self.items[index];
            if item.shares.is_some() || item.fixed || item.main <= 0.0 {
                continue;
            }
            let length = (item.main - deficit).max(0.0);
            deficit -= item.main - length;
            item.main = length;
            item.need = length;
            item.clipped = true;
        }
    }

    /// Works out the line's cross length, and measures the children that
    /// stretch across it at that length. Returns the cross length.
    fn stretch(&mut self, cx: &mut LayoutCx<'_>, cross_min: f64) -> f64 {
        let natural = self
            .items
            .iter()
            .filter(|item| !item.fills_across)
            .map(|item| item.cross)
            .fold(0.0, f64::max);
        let cross = if self.cross_tight {
            self.cross_max
        } else {
            natural.max(cross_min).min(self.cross_max)
        };
        for index in 0..self.items.len() {
            let item = self.items[index];
            if !item.stretch || item.cross == cross || item.measures >= 2 {
                continue;
            }
            let main = match item.shares {
                Some(_) => (item.main, item.main),
                None => (0.0, self.avail),
            };
            self.measure(cx, index, self.axis.room(main, (cross, cross)));
            if item.clipped {
                self.items[index].main = item.main;
            }
        }
        cross
    }
}

/// The lengths `filling` take from `left`: shares of it, each at least its
/// smallest length, and the rest shared again among the others.
fn shares(filling: &[Item], left: f64) -> Vec<f64> {
    let mut held: Vec<Option<f64>> = vec![None; filling.len()];
    loop {
        let free = left - held.iter().flatten().sum::<f64>();
        // Summed as floats: a few children of `Share(u32::MAX)` pass u32.
        let weight: f64 = filling
            .iter()
            .zip(&held)
            .filter(|(_, held)| held.is_none())
            .map(|(item, _)| f64::from(item.shares.unwrap_or(0)))
            .sum();
        let each = if weight == 0.0 { 0.0 } else { free.max(0.0) / weight };
        let mut settled = true;
        for (item, held) in filling.iter().zip(&mut held) {
            if held.is_none() && item.least > each * f64::from(item.shares.unwrap_or(0)) {
                *held = Some(item.least);
                settled = false;
            }
        }
        if settled {
            return filling
                .iter()
                .zip(held)
                .map(|(item, held)| held.unwrap_or(each * f64::from(item.shares.unwrap_or(0))))
                .collect();
        }
    }
}

/// The shrink priorities of `items`, lowest first, each once.
fn priorities(items: &[Item]) -> Vec<i32> {
    let mut levels: Vec<i32> = items.iter().map(|item| item.priority).collect();
    levels.sort_unstable();
    levels.dedup();
    levels
}

/// Places the children and returns the line's size.
fn place(cx: &mut LayoutCx<'_>, sizing: &Sizing, line: &Line, cross: f64) -> Size {
    let axis = line.axis;
    let baselines: Vec<Option<f64>> = (0..sizing.items.len())
        .map(|i| {
            (sizing.items[i].align == Align::Baseline).then(|| baseline_of(cx, i, &sizing.items[i]))
        })
        .collect();
    let above = baselines.iter().flatten().fold(0.0, |most: f64, b| most.max(*b));
    let below = sizing
        .items
        .iter()
        .zip(&baselines)
        .filter_map(|(item, baseline)| baseline.map(|b| item.cross - b))
        .fold(0.0, f64::max);
    let cross =
        if sizing.cross_tight { cross } else { cross.max(above + below).min(sizing.cross_max) };
    let total = sizing.items.iter().map(|item| item.main).sum::<f64>() + sizing.gaps;
    let mut along =
        if line.at_end && sizing.avail.is_finite() { (sizing.avail - total).max(0.0) } else { 0.0 };
    let order: Vec<usize> = if line.reversed {
        (0..sizing.items.len()).rev().collect()
    } else {
        (0..sizing.items.len()).collect()
    };
    for index in order {
        let item = &sizing.items[index];
        let offset = match baselines[index] {
            Some(baseline) => above - baseline,
            None => item.align.offset(cross, item.cross),
        };
        cx.place(index, axis.point(along, offset), axis.size(item.main, item.cross));
        along += item.main;
        if !item.nothing {
            along += line.gap;
        }
    }
    let main =
        if line.at_end && sizing.avail.is_finite() { sizing.avail.max(total) } else { total };
    axis.size(main, cross)
}

/// Where child `index`'s baseline sits, or its bottom when it has none.
fn baseline_of(cx: &LayoutCx<'_>, index: usize, item: &Item) -> f64 {
    cx.child_baseline(index).unwrap_or(item.cross)
}
