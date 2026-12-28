// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chart on the screen: it holds the model of what the last view said,
//! lays its plan out, draws it, and answers the pointer, the keys and the
//! screen reader.
//!
//! A chart of many items has its model and its reduction made on the CPU
//! pool, and shows what it showed until they are there. What the pointer is
//! over is the widget's own and is told to no one; what is chosen is the
//! app's, when it holds a selection.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size, Transform, Vector};
use dukui_text::{Numerals, TextStyle, Weight};
use dukui_tokens::Token;

use super::element::{ChartKind, Item};
use super::mark::Shape;
use super::model::{Model, Series};
use super::motion::Moves;
use super::paint::{Drawing, paint_field};
use super::plan::{Plan, plan};
use super::readout::{Reading, Readout};
use super::reduce::{Block, Cut, Drawn};
use super::said;
use super::table;
use super::ticks::Wall;
use super::window::Hold;
use crate::Priority;
use crate::access::{self, Action, Role};
use crate::element::{ElementKind, Node};
use crate::pool::ask::Ask;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, Constraints, Edge, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, PopupEvent, Surface, SurfaceKind,
    UpdateCx,
};
use crate::window_tree::env::Env;

/// The size of a chart that nothing says the size of.
const NATURAL: Size = Size::new(360.0, 220.0);

/// How many items are mapped and reduced on the UI thread: what it does in
/// about a millisecond. More go to the pool.
const AT_ONCE: usize = 20_000;

/// The longest time between the two presses of a double press, and how far
/// apart they may be.
const DOUBLE_PRESS: Duration = Duration::from_millis(500);
const DOUBLE_REACH: f64 = 6.0;

/// How far the pointer goes, held down, before it chooses a range.
const DRAG_LEAST: f64 = 4.0;

/// How far from a point the pointer is still on it, and how many points or
/// squares about the pointer are looked at for that.
const REACH: f64 = 24.0;
const MOST_NEAR: usize = 10_000;

/// The most series that the card beside a place reads: the table has all.
const MOST_READ: usize = 16;

/// Page Up and Page Down go this part of the way.
const PAGE: f64 = 0.1;

/// What the pointer or the keys are on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    /// A place along, which the items of several series may have.
    Place(f64),
    /// A point or a square: of the series, at the place along and up.
    Item(usize, f64, f64),
    /// A slice of a pie.
    Slice(usize),
}

/// A press that is held down.
#[derive(Clone, Copy)]
struct Press {
    at: Point,
    /// The place along it began at.
    from: f64,
    /// Whether the pointer went far enough to choose a range.
    drags: bool,
}

pub(super) struct ChartWidget {
    /// What it shows, which `model` is made of.
    pub(super) kind: ChartKind,
    wall: Wall,
    pub(super) model: Arc<Model>,
    /// What the view said while the pool makes the model of it, and that
    /// model. The chart shows what it showed until then.
    asked: Option<(ChartKind, Ask<Model>)>,
    /// What the view says since, whose model is made after that one: data
    /// that changes faster than it is gone through still shows.
    coming: Option<ChartKind>,
    pub(super) plan: Option<Plan>,
    drawn: Cuts,
    /// The way to it from what the chart showed before.
    moves: Moves,
    /// The same of the whole data, for the strip under the plot.
    strip: Cuts,
    /// Where the pointer is while it is over the chart, and what it is over.
    pointer: Option<Point>,
    over: Option<On>,
    /// What the keys are on, where the app holds no selection, and which
    /// series they follow.
    on: Option<On>,
    series: usize,
    /// Whether the keys moved it last, so that its readout shows.
    by_keys: bool,
    press: Option<Press>,
    /// A drag that moves or sizes the part that shows.
    pub(super) hold: Option<Hold>,
    /// How far along the wheel went that the part has not.
    pub(super) drift: f64,
    /// The last press, when it was in microseconds and where.
    pressed: Option<(u64, Point)>,
    /// The card beside what the person is on.
    readout: Option<Readout>,
    /// Changes whenever the card or its place does.
    readout_version: u64,
    /// The data as a table, while it shows, and how often it was made.
    table: Option<Rc<Node>>,
    table_version: u64,
}

/// The series of a model, cut to a plan.
#[derive(Default)]
pub(super) struct Cuts {
    /// What they are cut to, or will be once `asked` is there.
    pub(super) to: Option<Cut>,
    /// The model they are of, whose items they name.
    pub(super) of: Arc<Model>,
    pub(super) drawn: Vec<Drawn>,
    asked: Option<Ask<(Arc<Model>, Vec<Drawn>)>>,
}

impl Cuts {
    /// Cuts `model` to `cut` unless it is: on the pool if it `is_long`, one
    /// after the other, so that a size that changes all the time shows.
    fn make(&mut self, model: &Arc<Model>, cut: Cut, is_long: bool, env: &Env) {
        if !is_long {
            self.asked = None;
            if self.to != Some(cut) || !Arc::ptr_eq(&self.of, model) {
                (self.of, self.drawn) = (Arc::clone(model), cut.all(model));
            }
        } else if self.asked.is_none() && (self.to != Some(cut) || !Arc::ptr_eq(&self.of, model)) {
            let model = Arc::clone(model);
            let work = move || {
                let drawn = cut.all(&model);
                (model, drawn)
            };
            self.asked = Some(Ask::start(Priority::UserInitiated, env.pictures.waker(), work));
            self.take();
        } else {
            return;
        }
        self.to = Some(cut);
    }

    /// Takes what the pool has cut. Returns whether there was any.
    fn take(&mut self) -> bool {
        let Some((of, drawn)) = self.asked.as_ref().and_then(Ask::take) else { return false };
        (self.of, self.drawn, self.asked) = (of, drawn, None);
        true
    }

    fn is_ready(&self) -> bool {
        self.asked.as_ref().is_some_and(Ask::is_ready)
    }
}

impl ChartWidget {
    pub(super) fn new(kind: ChartKind, env: &Env) -> ChartWidget {
        let mut widget = ChartWidget {
            kind: kind.clone(),
            wall: Wall::of_person(),
            model: Arc::default(),
            asked: None,
            coming: None,
            plan: None,
            drawn: Cuts::default(),
            moves: Moves::default(),
            strip: Cuts::default(),
            pointer: None,
            over: None,
            on: None,
            series: 0,
            by_keys: false,
            press: None,
            hold: None,
            drift: 0.0,
            pressed: None,
            readout: None,
            readout_version: 0,
            table: None,
            table_version: 0,
        };
        widget.make_model(kind, env);
        widget
    }

    /// Each series as it is drawn, for a test.
    #[cfg(test)]
    pub(super) fn drawn_series(&self) -> &[Drawn] {
        &self.drawn.drawn
    }

    /// How many items the first series that is drawn has, for a test.
    #[cfg(test)]
    pub(super) fn drawn_items(&self) -> usize {
        self.drawn.of.series.first().map_or(0, Series::len)
    }

    /// Whether there are so many items that the pool goes through them.
    fn is_long(kind: &ChartKind) -> bool {
        kind.layers.iter().map(|layer| layer.count).sum::<usize>() > AT_ONCE
    }

    /// Makes the model of `kind`, at once or on the pool, and shows it.
    fn make_model(&mut self, kind: ChartKind, env: &Env) {
        if !Self::is_long(&kind) {
            (self.asked, self.coming) = (None, None);
            let model = Model::new(&kind.layers, &kind.scales);
            self.show(kind, model);
            return;
        }
        let (layers, scales) = (kind.layers.clone(), kind.scales.clone());
        let work = move || Model::new(&layers, &scales);
        let ask = Ask::start(Priority::UserInitiated, env.pictures.waker(), work);
        self.asked = Some((kind, ask));
        self.take_model();
    }

    /// Shows `kind`, whose data makes `model`.
    fn show(&mut self, kind: ChartKind, model: Model) {
        model.warn();
        (self.kind, self.model) = (kind, Arc::new(model));
        self.table_again();
        self.look_again();
    }

    /// Takes the model that the pool made. Returns whether there was one.
    fn take_model(&mut self) -> bool {
        let Some(model) = self.asked.as_ref().and_then(|(_, ask)| ask.take()) else {
            return false;
        };
        if let Some((kind, _)) = self.asked.take() {
            self.show(kind, model);
        }
        true
    }

    /// Cuts the series to the plan, and to its strip, unless they are.
    fn make_drawn(&mut self, env: &Env, scale: f64) {
        let Some(plan) = &self.plan else { return };
        let is_long = Self::is_long(&self.kind);
        // What the pool cuts stays until it is there, and then just shows.
        let is_other = !is_long && !Arc::ptr_eq(&self.drawn.of, &self.model);
        let before = is_other.then(|| std::mem::take(&mut self.drawn));
        self.drawn.make(&self.model, plan.cut(scale), is_long, env);
        if let Some(before) = before {
            self.moves.begin(before, &self.drawn, env.reduce_motion);
        }
        self.moves.show(&self.drawn);
        match plan.of_strip() {
            Some(strip) => self.strip.make(&self.model, strip.cut(scale), is_long, env),
            None => self.strip = Cuts::default(),
        }
    }

    /// Whether each item is gone to by itself, and not all at a place along
    /// together: points and squares stand over one another there.
    fn picks_items(&self) -> bool {
        let series = &self.model.series;
        let alone = |series: &Series| matches!(series.shape, Shape::Point | Shape::Rect);
        !series.is_empty() && series.iter().all(alone)
    }

    /// The step of the point or square `(series, along, up)`; none once the
    /// data has it no more.
    fn step_of(&self, (series, along, up): (usize, f64, f64)) -> Option<usize> {
        let series = self.model.series.get(series)?;
        let mut there = series.first_from(along)..series.len();
        there
            .find(|step| series.along(*step) != along || series.value(*step) == up)
            .filter(|step| series.along(*step) == along)
    }

    /// The place along of `on`.
    fn along_of(&self, on: On) -> Option<f64> {
        match on {
            On::Place(along) | On::Item(_, along, _) => Some(along),
            On::Slice(slice) => self.model.slices.get(slice).map(|slice| slice.along),
        }
    }

    /// What is chosen: the app's selection, or where the keys went when it
    /// holds none.
    fn chosen(&self) -> Option<On> {
        if self.kind.select.is_none() {
            return self.on;
        }
        let along = self.kind.selected.as_ref()?.along(&self.model.along)?;
        // Of several items at that place, the one that the keys are on.
        if let Some(on) = self.on.filter(|on| self.along_of(*on) == Some(along)) {
            return Some(on);
        }
        if self.model.slices.is_empty() {
            return Some(On::Place(along));
        }
        self.model.slices.iter().position(|slice| slice.along == along).map(On::Slice)
    }

    /// The place along that is chosen.
    pub(super) fn chosen_along(&self) -> Option<f64> {
        self.along_of(self.chosen()?).filter(|_| self.model.slices.is_empty())
    }

    /// The span that the app holds as chosen.
    fn span(&self) -> Option<(f64, f64)> {
        let (from, to) = self.kind.range.as_ref()?;
        let way = &self.model.along;
        Some((from.along(way)?, to.along(way)?))
    }

    /// What the pointer is over, or else what is chosen.
    fn shown(&self) -> Option<On> {
        self.over.or_else(|| self.chosen())
    }

    /// An item at the place `along`: of the series the keys follow, if it
    /// has one there.
    pub(super) fn item_at(&self, along: f64) -> Option<Item> {
        let of = |series: &Series| Some((series.layer?, series.item(series.at(along)?)));
        let followed = self.model.series.get(self.series).and_then(of);
        followed.or_else(|| self.model.series.iter().find_map(of))
    }

    fn item_of(&self, on: On) -> Option<Item> {
        match on {
            On::Place(along) => self.item_at(along),
            On::Item(series, along, up) => {
                let step = self.step_of((series, along, up))?;
                let series = &self.model.series[series];
                Some((series.layer?, series.item(step)))
            }
            On::Slice(slice) => self.model.slices.get(slice)?.item,
        }
    }

    /// Goes to `on`, and sends the app's command for it.
    fn go_to(&mut self, cx: &mut EventCx<'_>, on: On) {
        let before = self.chosen();
        if before == Some(on) {
            return;
        }
        self.on = Some(on);
        // Another square of the same column has the x that is chosen.
        let same_x = before.and_then(|on| self.along_of(on)) == self.along_of(on);
        if !same_x
            && let Some(select) = &self.kind.select
            && let Some(item) = self.item_of(on)
            && let Some(act) = select(Some(item))
        {
            cx.send_edit(act);
        }
        cx.accessibility_changed();
    }

    /// Lets go of what is chosen. Returns whether there was any.
    fn let_go(&mut self, cx: &mut EventCx<'_>) -> bool {
        let had = self.chosen().is_some() || self.kind.range.is_some();
        (self.on, self.over) = (None, None);
        if self.kind.selected.is_some()
            && let Some(act) = self.kind.select.as_ref().and_then(|select| select(None))
        {
            cx.send_edit(act);
        }
        if self.kind.range.is_some()
            && let Some(act) = self.kind.select_range.as_ref().and_then(|select| select(None))
        {
            cx.send_edit(act);
        }
        cx.accessibility_changed();
        had
    }

    /// Chooses the span from `from` to `to`, whichever is first.
    fn choose_span(&self, cx: &mut EventCx<'_>, from: f64, to: f64) {
        let (first, last) = (from.min(to), from.max(to));
        if self.span() == Some((first, last)) {
            return;
        }
        let items = self.item_at(first).zip(self.item_at(last));
        let send = self.kind.select_range.as_ref();
        if let Some(act) = send.zip(items).and_then(|(select, items)| select(Some(items))) {
            cx.send_edit(act);
        }
    }

    fn activate(&self, cx: &mut EventCx<'_>, on: On) -> bool {
        let act = self.item_of(on).and_then(|item| (self.kind.activate.as_ref()?)(item));
        let sent = act.is_some();
        if let Some(act) = act {
            cx.send(act);
        }
        sent
    }

    /// What is at `point`, which is from the chart's corner.
    fn at_point(&self, point: Point) -> Option<On> {
        let plan = self.plan.as_ref().filter(|plan| !plan.compact)?;
        let Some(ring) = plan.ring else {
            let near = plan.plot.outset(2.0).contains(point);
            let along = plan.along_at(point);
            if near && self.picks_items() {
                return self.item_near(plan, point);
            }
            return near.then(|| self.model.nearest(along)).flatten().map(On::Place);
        };
        let from = point - ring.center;
        let away = from.x.hypot(from.y);
        let hole = ring.radius * self.model.inner;
        if away > ring.radius || away < hole {
            return None;
        }
        let levels = self.model.slices.iter().map(|slice| slice.level).max()? + 1;
        let level = ((away - hole) / (ring.radius - hole) * levels as f64) as usize;
        let turn = (from.x.atan2(-from.y) / std::f64::consts::TAU).rem_euclid(1.0);
        let turn = if plan.mirrored { 1.0 - turn } else { turn };
        let on = |slice: &super::model::Slice| {
            slice.level == level.min(levels - 1)
                && (slice.start..slice.start + slice.sweep).contains(&turn)
        };
        self.model.slices.iter().position(on).map(On::Slice)
    }

    /// The square under `point`, or the point nearest to it within reach.
    fn item_near(&self, plan: &Plan, point: Point) -> Option<On> {
        let along = plan.along_at(point);
        let beside = f64::max(self.model.step / 2.0, REACH / plan.wide(1.0));
        let mut nearest: Option<(f64, On)> = None;
        for (index, series) in self.model.series.iter().enumerate() {
            let first =
                if series.along_end(0).is_some() { 0 } else { series.first_from(along - beside) };
            // Of more than the eye can part, the last that begin before it.
            let last = series.first_from(along + beside);
            for step in first.max(last.saturating_sub(MOST_NEAR))..last {
                let (at, up) = (series.along(step), series.value(step));
                let away = if series.shape == Shape::Rect {
                    let block = Block::of(series, step);
                    if !plan.square(series.on_end, &block, self.model.step).contains(point) {
                        continue;
                    }
                    0.0
                } else {
                    let from = plan.point(at, series.low_high(step).1, series.on_end) - point;
                    from.x.hypot(from.y)
                };
                // The last of several is drawn over the others.
                if away <= REACH && nearest.is_none_or(|(least, _)| away <= least) {
                    nearest = Some((away, On::Item(index, at, up)));
                }
            }
        }
        nearest.map(|(_, on)| on)
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let point = pointer.position();
        let before = self.over;
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => {
                self.pointer = Some(point);
                self.over = self.at_point(point);
                self.by_keys = false;
                match self.hold {
                    Some(hold) => self.go_on(cx, hold, point),
                    None => self.drag(cx, point),
                }
            }
            PointerPhase::Down => {
                let holds = self.take_hold(point);
                if holds && self.is_in_strip(point) {
                    return Handled::Yes;
                }
                let Some(on) = self.at_point(point) else { return Handled::No };
                self.over = Some(on);
                if self.pressed_twice(pointer.time(), point) && self.activate(cx, on) {
                    return Handled::Yes;
                }
                if let On::Place(from) | On::Item(_, from, _) = on {
                    self.press = Some(Press { at: point, from, drags: false });
                    self.follow(point, on);
                }
                self.by_keys = false;
                self.go_to(cx, on);
            }
            PointerPhase::Up => (self.press, self.hold) = (None, None),
            PointerPhase::Leave => (self.pointer, self.over) = (None, None),
            PointerPhase::Cancel => {
                (self.pointer, self.over) = (None, None);
                (self.press, self.hold) = (None, None);
            }
            // They go on to what the chart lies in.
            PointerPhase::Scroll | PointerPhase::PenGesture => return Handled::No,
        }
        if before != self.over {
            self.look_again();
            cx.repaint();
        }
        Handled::Yes
    }

    /// The keys follow the series that is nearest to a press.
    fn follow(&mut self, point: Point, on: On) {
        let along = match on {
            On::Place(along) => along,
            On::Item(series, ..) => {
                self.series = series;
                return;
            }
            On::Slice(_) => return,
        };
        let Some(plan) = &self.plan else { return };
        let away = |series: &Series| {
            let step = series.at(along).filter(|step| series.reads(*step))?;
            let at = plan.point(along, series.low_high(step).1, series.on_end);
            Some((at - point).x.hypot((at - point).y))
        };
        let nearest = self
            .model
            .series
            .iter()
            .enumerate()
            .filter_map(|(index, series)| Some((index, away(series)?)))
            .min_by(|one, other| one.1.total_cmp(&other.1));
        self.series = nearest.map_or(self.series, |(index, _)| index);
    }

    /// A press that goes on across the chart chooses what it goes over.
    fn drag(&mut self, cx: &mut EventCx<'_>, point: Point) {
        let Some(mut press) = self.press else { return };
        if self.kind.select_range.is_none() {
            if let Some(on) = self.over {
                self.go_to(cx, on);
            }
            return;
        }
        let away = point - press.at;
        press.drags |= away.x.hypot(away.y) >= DRAG_LEAST;
        self.press = Some(press);
        if press.drags
            && let Some(to) = self.over.and_then(|on| self.along_of(on))
        {
            self.choose_span(cx, press.from, to);
        }
    }

    /// Whether the press at `at`, at `time`, is the second of a double press.
    fn pressed_twice(&mut self, time: u64, at: Point) -> bool {
        let twice = self.pressed.is_some_and(|(before, place)| {
            Duration::from_micros(time.saturating_sub(before)) <= DOUBLE_PRESS
                && (place - at).x.hypot((place - at).y) <= DOUBLE_REACH
        });
        self.pressed = (!twice).then_some((time, at));
        twice
    }

    /// Where `key` takes the keys from what is chosen.
    fn key_move(&self, key: Named) -> Option<On> {
        let model = &self.model;
        if !model.slices.is_empty() {
            let last = model.slices.len() - 1;
            let at = match self.chosen() {
                Some(On::Slice(at)) => Some(at),
                _ => None,
            };
            let to = match (key, at) {
                (Named::Home, _) => 0,
                (Named::End, _) => last,
                (Named::Right | Named::Down, None) => 0,
                (Named::Left | Named::Up, None) => last,
                (Named::Right | Named::Down, Some(at)) => (at + 1).min(last),
                (Named::Left | Named::Up, Some(at)) => at.saturating_sub(1),
                _ => return None,
            };
            return Some(On::Slice(to));
        }
        let (first, last) = model.ends()?;
        if self.picks_items() {
            return self.item_move(key);
        }
        let at = self.chosen_along();
        let page = (last - first) * PAGE;
        // Categories up the chart are read from the top down.
        let (forward, back) =
            if model.flat { (Named::Down, Named::Up) } else { (Named::Right, Named::Left) };
        let to = match (key, at) {
            (Named::Home, _) => first,
            (Named::End, _) => last,
            (key, None) if key == forward || key == Named::PageDown => first,
            (key, None) if key == back || key == Named::PageUp => last,
            (key, Some(at)) if key == forward => model.next(at, true).unwrap_or(at),
            (key, Some(at)) if key == back => model.next(at, false).unwrap_or(at),
            (Named::PageDown, Some(at)) => {
                let least = model.next(at, true).unwrap_or(at);
                model.nearest(at + page).unwrap_or(at).max(least)
            }
            (Named::PageUp, Some(at)) => {
                let most = model.next(at, false).unwrap_or(at);
                model.nearest(at - page).unwrap_or(at).min(most)
            }
            _ => return None,
        };
        Some(On::Place(to))
    }

    /// Where `key` takes the keys from the point or the square they are on:
    /// from square to square of a row and of a column, and along the points
    /// of a series and to those of the next.
    fn item_move(&self, key: Named) -> Option<On> {
        let model = &self.model;
        let on = |series: usize, step: usize| {
            On::Item(series, model.series[series].along(step), model.series[series].value(step))
        };
        let chosen = match self.chosen() {
            Some(On::Item(series, along, up)) => {
                self.step_of((series, along, up)).map(|step| (series, step))
            }
            Some(On::Place(along)) => {
                let mut series = model.series.iter().enumerate();
                series.find_map(|(index, series)| Some((index, series.at(along)?)))
            }
            _ => None,
        };
        let first_of = |index: usize| {
            let series = &model.series[index];
            (0..series.len()).find(|step| series.reads(*step))
        };
        let Some((index, step)) = chosen else {
            let (index, first) =
                (0..model.series.len()).find_map(|index| Some((index, first_of(index)?)))?;
            let series = &model.series[index];
            let last = (0..series.len()).rev().find(|step| series.reads(*step));
            return match key {
                Named::Right | Named::Down | Named::Home | Named::PageDown => {
                    Some(on(index, first))
                }
                Named::Left | Named::Up | Named::End | Named::PageUp => Some(on(index, last?)),
                _ => None,
            };
        };
        let series = &model.series[index];
        let is_square = series.shape == Shape::Rect;
        let (along, up) = (series.along(step), series.value(step));
        let in_row = |other: &usize| {
            let value = series.value(*other);
            if is_square { value == up } else { !value.is_nan() }
        };
        let page = self.plan.as_ref().map_or(0.0, |plan| plan.along.width() * PAGE);
        let to = match key {
            Named::Right => (step + 1..series.len()).find(in_row),
            Named::Left => (0..step).rev().find(in_row),
            Named::Home => (0..step).find(in_row),
            Named::End => (step + 1..series.len()).rev().find(in_row),
            Named::PageDown => (step + 1..series.len())
                .filter(in_row)
                .take_while(|to| series.along(*to) <= along + page)
                .last()
                .or_else(|| (step + 1..series.len()).find(in_row)),
            Named::PageUp => (0..step)
                .rev()
                .filter(in_row)
                .take_while(|to| series.along(*to) >= along - page)
                .last()
                .or_else(|| (0..step).rev().find(in_row)),
            Named::Up | Named::Down if is_square => {
                // Categories are read from the top down, numbers up.
                let down = self.plan.as_ref().is_some_and(|plan| plan.down);
                let more = (key == Named::Down) == down;
                let column = series.first_from(along)..series.len();
                let column = column.take_while(|other| series.along(*other) == along);
                let beyond = column.filter(|other| {
                    let value = series.value(*other);
                    if more { value > up } else { value < up }
                });
                let away = |step: &usize| (series.value(*step) - up).abs();
                beyond.min_by(|one, other| away(one).total_cmp(&away(other)))
            }
            Named::Up | Named::Down => {
                let mut others: Box<dyn Iterator<Item = usize>> = if key == Named::Down {
                    Box::new(index + 1..model.series.len())
                } else {
                    Box::new((0..index).rev())
                };
                let to = others.find_map(|other| {
                    let nearest = model.series[other].nearest(along)?;
                    // One without a reading is no point to go to.
                    let reads = model.series[other].reads(nearest);
                    Some(on(other, if reads { nearest } else { first_of(other)? }))
                });
                return Some(to.unwrap_or_else(|| on(index, step)));
            }
            _ => return None,
        };
        Some(on(index, to.unwrap_or(step)))
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        let table = !self.model.is_empty() && held.control && !held.alt && !held.logo;
        if pressed
            && table
            && matches!(key.key(), Key::Character(typed) if typed.eq_ignore_ascii_case("t"))
        {
            self.show_table(cx, self.table.is_none());
            return Handled::Yes;
        }
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let named = match key.key() {
            Key::Named(named) => named,
            Key::Character(typed) if self.zoom_by_key(cx, typed) => return Handled::Yes,
            _ => return Handled::No,
        };
        let before = self.shown();
        // The keys across the way that the places go move between series.
        let (previous, next) =
            if self.model.flat { (Named::Left, Named::Right) } else { (Named::Up, Named::Down) };
        match *named {
            Named::Escape => {
                if !self.let_go(cx) {
                    return Handled::No;
                }
            }
            Named::Enter => {
                let sent = self.chosen().is_some_and(|on| self.activate(cx, on));
                return if sent { Handled::Yes } else { Handled::No };
            }
            named
                if (named == previous || named == next)
                    && self.model.series.len() > 1
                    && !self.picks_items() =>
            {
                // The series stand in the legend from the first down.
                let last = self.model.series.len() - 1;
                self.series = if named == next {
                    (self.series + 1).min(last)
                } else {
                    self.series.saturating_sub(1)
                };
                self.by_keys = true;
                cx.accessibility_changed();
            }
            named => {
                let Some(on) = self.key_move(named) else { return Handled::No };
                self.over = None;
                self.by_keys = true;
                if let On::Item(series, ..) = on {
                    self.series = series;
                }
                let to = self.along_of(on).filter(|_| self.model.slices.is_empty());
                match (to, self.chosen_along()) {
                    (Some(to), Some(at)) if held.shift && self.kind.select_range.is_some() => {
                        // The end that the keys are on moves, the other stays.
                        let from = match self.span() {
                            Some((first, last)) if first == at => last,
                            Some((first, last)) if last == at => first,
                            _ => at,
                        };
                        self.go_to(cx, on);
                        self.choose_span(cx, from, to);
                    }
                    _ => self.go_to(cx, on),
                }
                if let Some(along) = to {
                    self.keep_shown(cx, along);
                }
            }
        }
        if before != self.shown() || self.by_keys {
            self.look_again();
            cx.repaint();
        }
        Handled::Yes
    }

    /// Shows the data as a table, or takes the table away.
    fn show_table(&mut self, cx: &mut EventCx<'_>, shows: bool) {
        let table = shows.then(|| table::content(&self.model, &self.kind, self.wall));
        self.table = table;
        self.table_version += 1;
        // The card would lie over the table.
        (self.over, self.by_keys) = (None, false);
        self.look_again();
        cx.repaint();
    }

    /// Makes the table that shows of what the model has.
    fn table_again(&mut self) {
        if self.table.is_some() {
            self.table = Some(table::content(&self.model, &self.kind, self.wall));
            self.table_version += 1;
        }
    }

    /// Whether one series of bars is all there is, whose value stands over
    /// the bar that is lit and needs no card.
    fn names_its_bar(&self) -> bool {
        matches!(self.model.series.as_slice(), [only] if only.shape == Shape::Bar)
    }

    /// Says anew what the card beside the place shows.
    fn look_again(&mut self) {
        let compact = self.plan.as_ref().is_none_or(|plan| plan.compact);
        let on = self.over.or_else(|| self.chosen().filter(|_| self.by_keys));
        let readout = match on {
            Some(On::Place(along)) if !compact && !self.names_its_bar() => {
                let shows = self.plan.as_ref().is_some_and(|plan| plan.along.contains(along));
                self.readout_at(along).filter(|_| shows)
            }
            Some(On::Item(series, along, up)) if !compact => {
                let shows = self.plan.as_ref().is_some_and(|plan| plan.along.contains(along));
                self.readout_of_item((series, along, up)).filter(|_| shows)
            }
            Some(On::Slice(slice)) if !compact => self.readout_of(slice),
            _ => None,
        };
        self.readout = readout;
        self.readout_version += 1;
    }

    fn readout_of_item(&self, item: (usize, f64, f64)) -> Option<Readout> {
        let step = self.step_of(item)?;
        let (model, kind, series) = (&*self.model, &self.kind, &self.model.series[item.0]);
        let line = Reading {
            number: series.number,
            token: series.token,
            name: series.name.clone(),
            value: said::value(model, kind, series, Some(step), self.wall),
        };
        let title = said::title(model, kind, series, step, self.wall);
        Some(Readout { title, lines: vec![line] })
    }

    fn readout_of(&self, slice: usize) -> Option<Readout> {
        let shown = self.model.slices.get(slice)?;
        let way = super::model::Way::default();
        let value = said::words(shown.value, &way, &self.kind.y_axis, self.wall);
        let share = crate::format::percent(shown.sweep);
        let value = Text::message("dukui-chart-part").arg("value", value).arg("share", share);
        let line = Reading { number: None, token: None, name: None, value };
        Some(Readout { title: shown.name.clone(), lines: vec![line] })
    }

    fn readout_at(&self, along: f64) -> Option<Readout> {
        let (model, kind) = (&*self.model, &self.kind);
        let there = |series: &&Series| series.at(along).is_some();
        let first = model.series.iter().find(there)?;
        let title = said::place(model, kind, first, first.at(along)?, self.wall);
        let lines = model
            .series
            .iter()
            .filter(there)
            .take(MOST_READ)
            .map(|series| Reading {
                number: series.number,
                token: series.token,
                name: series.name.clone(),
                value: said::value(model, kind, series, series.at(along), self.wall),
            })
            .collect();
        Some(Readout { title, lines })
    }

    /// The value over the one bar that is lit.
    fn paint_value(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, along: f64) {
        let (Some(plan), [series]) = (&self.plan, self.model.series.as_slice()) else { return };
        let Some(step) = series.at(along).filter(|step| series.reads(*step)) else { return };
        let value = said::value(&self.model, &self.kind, series, Some(step), self.wall);
        let style = TextStyle::caption().weight(Weight::Bold).numerals(Numerals::Tabular);
        let words = cx.layout_text(&cx.walk.env.text(&value), &style, None);
        let end = plan.point(along, series.low_high(step).1, series.on_end);
        let at = if plan.flat {
            Point::new(end.x + 5.0, end.y - words.height() / 2.0)
        } else {
            let below = series.value(step) < 0.0;
            let top = if below { end.y + 3.0 } else { end.y - words.height() - 3.0 };
            Point::new(end.x - words.width() / 2.0, top)
        };
        words.paint(painter, at, cx.color(Token::Text));
    }

    /// What the reader is told the chart is on.
    fn said(&self) -> Option<Text> {
        match self.chosen()? {
            On::Place(along) => {
                let series = self.model.series.get(self.series).or(self.model.series.first())?;
                let step = series.at(along);
                said::item(&self.model, &self.kind, series, (step, along), self.wall)
            }
            On::Item(index, along, up) => {
                let step = self.step_of((index, along, up))?;
                let series = &self.model.series[index];
                said::item(&self.model, &self.kind, series, (Some(step), along), self.wall)
            }
            On::Slice(slice) => said::slice(&self.model, &self.kind, slice, self.wall),
        }
    }
}

impl AnyWidget for ChartWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<ChartKind>() else { return };
        let mut next = next.clone();
        // What the view said last, which the pool may still be at.
        let asked = self.asked.as_ref().map(|(kind, _)| kind);
        let last = self.coming.as_ref().or(asked).unwrap_or(&self.kind);
        let mut same = next.layers.len() == last.layers.len() && next.scales == last.scales;
        for (layer, last) in next.layers.iter_mut().zip(&last.layers) {
            same &= layer.same_as(last);
        }
        let wall = Wall::of_person();
        let dressed = next.x_axis == last.x_axis
            && next.y_axis == last.y_axis
            && next.y_axis_end == last.y_axis_end
            && next.legend == last.legend
            && next.center == last.center
            && next.compact == last.compact
            && next.sunken == last.sunken
            && next.visible == last.visible
            && next.overview == last.overview
            && wall == self.wall;
        let chosen = next.selected == self.kind.selected && next.range == self.kind.range;
        let described = next.described == last.described;
        self.wall = wall;
        // What is chosen shows at once, whichever data it is of.
        (self.kind.selected, self.kind.range) = (next.selected.clone(), next.range.clone());
        match (&mut self.asked, same) {
            (None, true) => self.kind = next,
            (None, false) => self.make_model(next, cx.env),
            (Some((kind, _)), true) if self.coming.is_none() => *kind = next,
            (Some(_), _) => self.coming = Some(next),
        }
        if !same || !dressed {
            self.table_again();
            cx.relayout();
        }
        if !chosen || !same || !dressed {
            self.look_again();
            cx.repaint();
        }
        if !(chosen && same && dressed && described) {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if self.asked.is_none()
            && let Some(coming) = self.coming.take()
        {
            self.make_model(coming, cx.env());
        }
        let finite = |given: f64, natural: f64| if given.is_finite() { given } else { natural };
        let size = room.fit(Size::new(
            finite(room.max.width, NATURAL.width),
            finite(room.max.height, NATURAL.height),
        ));
        let waits = self.asked.is_some();
        let plan = plan(cx, &self.kind, &self.model, size, (self.wall, waits));
        let before = self.plan.replace(plan).map(|before| before.along);
        self.make_drawn(cx.env(), cx.scale());
        // The data goes on under a pointer that rests.
        let over = self.over.and(self.pointer).and_then(|point| self.at_point(point));
        if over != self.over || before != self.plan.as_ref().map(|plan| plan.along) {
            self.over = over;
            self.look_again();
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        if self.kind.sunken {
            paint_field(cx, painter, bounds);
        }
        let Some(plan) = &self.plan else { return };
        let on = self.shown();
        let at = match on {
            Some(On::Place(along)) => Some(along),
            _ => None,
        };
        let slice = match on {
            Some(On::Slice(slice)) => Some(slice),
            _ => None,
        };
        let item = match on {
            Some(On::Item(series, along, up)) => {
                self.step_of((series, along, up)).map(|step| (series, step))
            }
            _ => None,
        };
        let to_chart = Transform::translate(Vector::new(bounds.left(), bounds.top()));
        let moving = self.moves.shown();
        painter.transform(to_chart, |painter| {
            let drawing = Drawing {
                cx,
                plan,
                model: &self.model,
                drawn: moving.map_or(&self.drawn.drawn, |(drawn, _)| drawn),
                slices: moving.map_or(&self.model.slices, |(_, slices)| slices),
                drawn_of: &self.drawn.of,
                at,
                item,
                span: self.span(),
                slice,
                gray: false,
            };
            drawing.paint(painter);
            if let Some(strip) = plan.of_strip() {
                let all = Drawing {
                    plan: &strip,
                    drawn: &self.strip.drawn,
                    drawn_of: &self.strip.of,
                    at: None,
                    item: None,
                    span: None,
                    slice: None,
                    gray: true,
                    ..drawing
                };
                all.paint_strip(painter, plan.frame());
            }
            if let Some(along) = at.filter(|_| self.names_its_bar() && !plan.compact) {
                self.paint_value(cx, painter, along);
            }
        });
    }

    fn focus(&self) -> Focus {
        let compact = self.plan.as_ref().is_some_and(|plan| plan.compact);
        if compact { Focus::None } else { Focus::Stop }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        if let Some(table) = &self.table {
            return Some(Surface {
                content: Rc::clone(table),
                version: self.table_version,
                kind: SurfaceKind::Popup {
                    anchor: None,
                    anchor_edge: Edge::Bottom,
                    gravity: Edge::Bottom,
                    offset: (0.0, 0.0),
                    grab: true,
                    pointer: true,
                },
            });
        }
        let readout = self.readout.as_ref()?;
        let plan = self.plan.as_ref()?;
        let anchor = match (self.over.or_else(|| self.chosen())?, plan.ring) {
            (On::Place(along), _) => {
                let at = plan.point(along, plan.up.low, false);
                let plot = plan.plot;
                if plan.flat {
                    Rect::new(Point::new(plot.left(), at.y), Size::new(plot.width(), 1.0))
                } else {
                    Rect::new(Point::new(at.x, plot.top()), Size::new(1.0, plot.height()))
                }
            }
            (On::Item(series, along, up), _) => {
                let step = self.step_of((series, along, up))?;
                let series = &self.model.series[series];
                if series.shape == Shape::Rect {
                    let block = Block::of(series, step);
                    plan.square(series.on_end, &block, self.model.step).intersect(&plan.plot)?
                } else {
                    let at = plan.point(along, series.low_high(step).1, series.on_end);
                    Rect::new(at, Size::new(1.0, 1.0)).outset(REACH / 4.0)
                }
            }
            (On::Slice(slice), Some(ring)) => {
                let slice = self.model.slices.get(slice)?;
                let middle = slice.start + slice.sweep / 2.0;
                let middle = if plan.mirrored { 1.0 - middle } else { middle };
                let angle = std::f64::consts::TAU * middle;
                let out = Vector::new(angle.sin(), -angle.cos()) * (ring.radius * 0.8);
                Rect::new(ring.center + out, Size::new(1.0, 1.0))
            }
            _ => return None,
        };
        Some(Surface {
            content: readout.content(),
            version: self.readout_version,
            kind: SurfaceKind::Popup {
                anchor: Some(anchor),
                anchor_edge: Edge::TopRight,
                gravity: Edge::BottomRight,
                offset: (12.0, 0.0),
                grab: false,
                pointer: false,
            },
        })
    }

    fn due(&self) -> Option<Duration> {
        let ready = self.asked.as_ref().is_some_and(|(_, ask)| ask.is_ready())
            || self.drawn.is_ready()
            || self.strip.is_ready();
        if ready { Some(Duration::ZERO) } else { self.moves.due() }
    }

    fn tick(&mut self, now: Duration) -> bool {
        let (model, drawn, strip) = (self.take_model(), self.drawn.take(), self.strip.take());
        let moved = self.moves.tick(now);
        self.moves.show(&self.drawn);
        model || drawn || strip || moved
    }

    #[cfg(feature = "testing")]
    fn settle(&mut self) -> bool {
        self.moves.settle()
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Scroll(scroll) => self.scroll(cx, scroll),
            Event::Focus(false) => {
                if std::mem::take(&mut self.by_keys) {
                    self.look_again();
                    cx.repaint();
                }
                Handled::No
            }
            Event::Popup(PopupEvent::Dismiss) => {
                self.show_table(cx, false);
                Handled::Yes
            }
            Event::Action(action) => {
                let to = match action {
                    Action::ShowTable => {
                        self.show_table(cx, true);
                        return Handled::Yes;
                    }
                    Action::Increment => {
                        self.key_move(if self.model.flat { Named::Down } else { Named::Right })
                    }
                    Action::Decrement => {
                        self.key_move(if self.model.flat { Named::Up } else { Named::Left })
                    }
                    Action::Default => {
                        let sent = self.chosen().is_some_and(|on| self.activate(cx, on));
                        return if sent { Handled::Yes } else { Handled::No };
                    }
                    _ => return Handled::No,
                };
                if let Some(on) = to {
                    self.go_to(cx, on);
                    cx.repaint();
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Chart);
        match &self.kind.described {
            Some(words) => node.set_name(words.clone()),
            None => node.set_name(said::summary(&self.model, &self.kind, self.wall)),
        }
        if let Some(said) = self.said() {
            node.set_value_text(said);
        }
        if !self.model.is_empty() {
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
            node.add_action(Action::ShowTable);
            node.add_command(access::TABLE_ID, Text::message("dukui-chart-show-table"));
            if self.kind.activate.is_some() && self.chosen().is_some() {
                node.add_action(Action::Default);
            }
        }
    }
}
