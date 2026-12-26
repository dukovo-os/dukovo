// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The flame graph: what was done in the chosen stretch, over its time from
//! left to right, and below each thing what lay in it.
//!
//! It is one stop of Tab's. Left and Right go to what is beside a thing, Up
//! to what it lies in, and Down to the first of what lies in it.

use dukui::access::{Action, Node, Role};
use dukui::prelude::*;
use dukui::widget::{
    AccessCx, BuildCx, Event, EventCx, Handled, KeyCode, KeyPhase, LayoutCx, PaintCx,
    PointerButton, TextLayout, UpdateCx, Widget,
};
use trace_model::chosen::{Block, Chosen, Part};
use trace_model::rows::Row;
use trace_model::{Thing, Time};

use super::command::TraceCommand;
use super::paint::{Bars, Laying, color, fitted, moved, ring, small};
use super::words;
use crate::look::{Rows, Step};

/// How far a row is below the one before, and how high its bars are.
const ROW: f64 = 27.0;
const BAR: f64 = 25.0;
/// The room above the first row, below the last one, and beside them.
const ABOVE: f64 = 10.0;
const BESIDE: f64 = 9.0;
/// How high the name of a thread is, above its rows.
const NAME: f64 = 19.0;

/// The element of the graph.
pub struct Flame {
    /// What it shows.
    pub rows: Rows,
    /// Which stretch.
    pub chosen: Chosen,
    /// What the panel is about.
    pub thing: Option<Thing>,
}

impl Flame {
    /// The element.
    pub fn into_element(self) -> Element<TraceCommand> {
        FlameWidget::element(self)
    }
}

/// The graph between two views.
struct FlameWidget {
    rows: Rows,
    chosen: Chosen,
    time: Time,
    thing: Option<Thing>,
    blocks: Vec<Block>,
    bars: Bars,
    /// The names of the threads, above their rows.
    names: Vec<(TextLayout, f64)>,
    width: f64,
}

/// A row of the graph, with the time of it that is shown.
struct Line<'a> {
    row: &'a Row,
    time: &'a Time,
    top: f64,
}

/// How high the names above the rows of `block` are: a frame has none, as
/// its threads are beside each other.
fn head_of(block: &Block) -> f64 {
    if block.root.is_some() { 0.0 } else { NAME }
}

impl FlameWidget {
    fn new(flame: &Flame) -> FlameWidget {
        let trace = flame.rows.trace();
        FlameWidget {
            blocks: flame.chosen.flame(trace, flame.rows.lanes()),
            time: flame.chosen.time(trace),
            rows: flame.rows.clone(),
            chosen: flame.chosen.clone(),
            thing: flame.thing,
            bars: Bars::default(),
            names: Vec::new(),
            width: 0.0,
        }
    }

    /// The rows of `part`, which begin at `top`.
    fn lines<'a>(
        &'a self,
        part: &'a Part,
        top: f64,
        depth: usize,
    ) -> impl Iterator<Item = Line<'a>> {
        let rows = self.rows.lanes().nest(part.thread).map_or(&[][..], |nest| &nest.rows);
        let shown = rows.iter().skip(part.skip).take(depth);
        shown.zip(0..).map(move |(row, number)| Line {
            row,
            time: &part.time,
            top: top + f64::from(number) * ROW,
        })
    }

    /// Each block, and where its first row is.
    fn placed(&self) -> impl Iterator<Item = (&Block, f64)> {
        self.blocks.iter().scan(ABOVE, |below, block| {
            let top = *below + head_of(block);
            *below = top + block.depth as f64 * ROW;
            Some((block, top))
        })
    }

    /// Where the bars are for the whole of the time.
    fn across(&self) -> (f64, f64) {
        (BESIDE, (self.width - 2.0 * BESIDE).max(1.0))
    }

    /// The thing at `at`.
    fn thing_at(&self, at: Point) -> Option<Thing> {
        let trace = self.rows.trace();
        let (left, width) = self.across();
        let part = (at.x - left) / width;
        if !(0.0..=1.0).contains(&part) {
            return None;
        }
        let length = (self.time.end - self.time.start) as f64;
        let moment = self.time.start + (part * length) as u64;
        let near = (length / width / 2.0) as u64;
        let time = moment.saturating_sub(near)..moment + near.max(1);
        let is_in = |top: f64| (top..top + BAR).contains(&at.y);
        self.placed().find_map(|(block, top)| {
            if block.root.is_some() && is_in(top) {
                return block.root;
            }
            let head = usize::from(block.root.is_some());
            let below = top + head as f64 * ROW;
            block.parts.iter().find_map(|part| {
                if part.time.end <= time.start || part.time.start >= time.end {
                    return None;
                }
                let time = time.start.max(part.time.start)..time.end.min(part.time.end);
                let mut lines = self.lines(part, below, block.depth - head);
                lines.find(|line| is_in(line.top)).and_then(|line| line.row.top(trace, &time))
            })
        })
    }
}

impl Widget<TraceCommand> for FlameWidget {
    type Element = Flame;

    fn build(flame: &Flame, _cx: &mut BuildCx<'_>) -> Self {
        FlameWidget::new(flame)
    }

    fn update(&mut self, flame: &Flame, cx: &mut UpdateCx<'_>) {
        if !self.rows.is_same(&flame.rows) || self.chosen != flame.chosen {
            *self = FlameWidget::new(flame);
            cx.relayout();
        } else if self.thing != flame.thing {
            self.thing = flame.thing;
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.width = room.max.width;
        let trace = self.rows.trace();
        let (left, width) = self.across();
        let whole = Laying {
            trace,
            time: &self.time,
            place: Rect::new(Point::new(left, 0.0), Size::new(width, BAR)),
            cuts: true,
        };
        let mut bars = Bars::default();
        let mut names = Vec::new();
        for (block, top) in self.placed() {
            let head = usize::from(block.root.is_some());
            if let Some(root) = block.root {
                let place = Rect::new(Point::new(left, top), Size::new(width, BAR));
                bars.add_one(cx, place, root, color(trace, root), &words::name(trace, root));
            } else if let Some(part) = block.parts.first() {
                let name = words::on_thread(trace, part.thread);
                let name = fitted(cx, &name, &small(), width);
                names.extend(name.map(|name| (name, top - NAME)));
            }
            for part in &block.parts {
                let (from, to) = (whole.x(part.time.start), whole.x(part.time.end));
                for line in self.lines(part, top + head as f64 * ROW, block.depth - head) {
                    let corner = Point::new(from, line.top);
                    let place = Rect::new(corner, Size::new((to - from).max(1.0), BAR));
                    let laying = Laying { trace, time: line.time, place, cuts: true };
                    let words = |thing| Some(words::name_and_size(trace, thing));
                    bars.add(cx, &laying, line.row, |thing| color(trace, thing), words);
                }
            }
        }
        let height =
            self.placed().last().map_or(0.0, |(block, top)| top + block.depth as f64 * ROW + ABOVE);
        (self.bars, self.names) = (bars, names);
        Size::new(self.width, height.max(room.min.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let corner = cx.bounds().origin;
        for (name, top) in &self.names {
            let at = Point::new(corner.x + BESIDE, corner.y + top);
            cx.draw_text(painter, name, at, cx.color(Token::Muted));
        }
        self.bars.paint(cx, painter, corner);
        if let Some(place) = self.thing.and_then(|thing| self.bars.place_of(thing)) {
            ring(cx, painter, moved(place, corner));
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, TraceCommand>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Down => {
                let thing = self.thing_at(pointer.position());
                match pointer.button() {
                    Some(PointerButton::Primary) => cx.send(TraceCommand::PickBelow(thing)),
                    Some(PointerButton::Secondary) => {
                        // The menu is that of what is under the pointer.
                        cx.send(TraceCommand::PickBelow(thing));
                        return Handled::No;
                    }
                    _ => return Handled::No,
                }
            }
            Event::Key(key) if key.phase() != KeyPhase::Up => {
                let held = key.modifiers();
                if held.control || held.alt || held.logo || held.shift {
                    return Handled::No;
                }
                let step = match key.code() {
                    KeyCode::ArrowRight => Step::Next,
                    KeyCode::ArrowLeft => Step::Back,
                    KeyCode::ArrowUp => Step::Out,
                    KeyCode::ArrowDown => Step::In,
                    KeyCode::Home => Step::First,
                    KeyCode::End => Step::Last,
                    KeyCode::Enter => {
                        cx.send(TraceCommand::CloseIn);
                        return Handled::Yes;
                    }
                    _ => return Handled::No,
                };
                cx.send(TraceCommand::GoBelow(step));
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Group);
        node.set_name(t!("flame-name"));
        if let Some(thing) = self.thing {
            node.set_value_text(words::in_full(self.rows.trace(), thing));
        }
        node.add_action(Action::Focus);
    }
}
