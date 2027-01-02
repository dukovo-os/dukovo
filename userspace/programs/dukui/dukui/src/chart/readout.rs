// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The readout: the card beside the place the person points at, with a line
//! for each series there. It lies on a surface of its own, so it may reach
//! past the window, and lets the pointer through.
//!
//! The chart itself tells the screen reader what it is on, so the card has
//! no node of its own.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, Numerals, TextStyle, Weight};
use dukui_tokens::Token;

use super::paint::{chip, series_token};
use super::plan::CHIP;
use crate::access;
use crate::controls::look::{from_start, tip_ground};
use crate::element::{Element, ElementKind, Kind, Node};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::floating::paint_shadow;

/// The room around the words, across and down, and the corner's radius.
const ROOM: (f64, f64) = (13.0, 10.0);
const RADIUS: f64 = 6.0;

/// The room between a chip, its name and its value, and between two lines.
const BESIDE: f64 = 9.0;
const BEFORE_VALUE: f64 = 18.0;
const UNDER: f64 = 5.0;

/// A line of the card: a series' number and token, its name and its value.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Reading {
    pub(super) number: Option<usize>,
    pub(super) token: Option<Token>,
    pub(super) name: Option<Text>,
    pub(super) value: Text,
}

/// What the card says.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Readout {
    pub(super) title: Text,
    pub(super) lines: Vec<Reading>,
}

impl Readout {
    /// The card as a surface's content.
    pub(super) fn content(&self) -> Rc<Node> {
        Element::<()>::new(Kind::Widget(Rc::new(self.clone())), Vec::new(), false).node
    }
}

impl ElementKind for Readout {
    fn name(&self) -> &'static str {
        "readout"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ReadoutWidget { said: self.clone(), title: None, lines: Vec::new(), high: 0.0 })
    }
}

struct ReadoutWidget {
    said: Readout,
    title: Option<Arc<Laid>>,
    /// Each line's name, if it has one, and its value.
    lines: Vec<(Option<Arc<Laid>>, Arc<Laid>)>,
    /// How high a line is, with the room under it.
    high: f64,
}

impl AnyWidget for ReadoutWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(said) = element.downcast_ref::<Readout>() else { return };
        if *said != self.said {
            self.said = said.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let bold = TextStyle::body().weight(Weight::Semibold).numerals(Numerals::Tabular);
        let lay = |words: &Text, style: &TextStyle| cx.line(&cx.env().text(words), style, None);
        let title = lay(&self.said.title, &bold);
        self.lines = self
            .said
            .lines
            .iter()
            .map(|line| {
                let name = line.name.as_ref().map(|name| lay(name, &TextStyle::body()));
                (name, lay(&line.value, &bold))
            })
            .collect();
        let widest = |sizes: &mut dyn Iterator<Item = f64>| sizes.fold(0.0, f64::max);
        let names = widest(
            &mut self.lines.iter().filter_map(|(name, _)| Some(name.as_ref()?.size().width)),
        );
        let values = widest(&mut self.lines.iter().map(|(_, value)| value.size().width));
        let named = if names > 0.0 { CHIP + BESIDE + names + BEFORE_VALUE } else { 0.0 };
        self.high = title.size().height + UNDER;
        let width = title.size().width.max(named + values) + 2.0 * ROOM.0;
        let height = self.high * (self.lines.len() + 1) as f64 - UNDER + 2.0 * ROOM.1;
        self.title = Some(title);
        room.fit(Size::new(width.ceil(), height.ceil()))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        paint_shadow(cx, painter, bounds, RADIUS);
        tip_ground(cx, painter, bounds, RADIUS);
        let inner = Rect::new(
            Point::new(bounds.left() + ROOM.0, bounds.top() + ROOM.1),
            Size::new(bounds.width() - 2.0 * ROOM.0, bounds.height() - 2.0 * ROOM.1),
        );
        let ink = cx.color(Token::Text);
        let mut put = |laid: &Laid, start: f64, top: f64| {
            let left = from_start(inner, cx.direction(), start, laid.size().width);
            laid.paint(painter, Point::new(left, top), ink, Antialias::Gray);
        };
        if let Some(title) = &self.title {
            put(title, 0.0, inner.top());
        }
        let mut tops = Vec::new();
        for (index, (name, value)) in self.lines.iter().enumerate() {
            let top = inner.top() + self.high * (index + 1) as f64;
            tops.push(top);
            let end = if name.is_some() { inner.width() - value.size().width } else { 0.0 };
            if let Some(name) = name {
                put(name, CHIP + BESIDE, top);
            }
            put(value, end, top);
        }
        for ((reading, (name, _)), top) in self.said.lines.iter().zip(&self.lines).zip(tops) {
            if name.is_some() {
                let left = from_start(inner, cx.direction(), 0.0, CHIP);
                let line = Size::new(CHIP, self.high - UNDER);
                let color = reading.token.unwrap_or_else(|| series_token(reading.number));
                painter.fill(&chip(Rect::new(Point::new(left, top), line)), cx.color(color));
            }
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
