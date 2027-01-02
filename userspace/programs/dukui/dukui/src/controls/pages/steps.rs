// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A flow of steps: the numbered steps above a stack of pages, which
//! `pages(..).steps(..)` shows, and the Back button at a page's foot, which
//! `Page::step_buttons` shows.
//!
//! The steps are one row, each a ring with its number (a check where it is
//! done) and its title. The step the person is at has a warm ring and a
//! bold title; later ones are gray. A row too narrow for them says "Step 2
//! of 4: What" in their place. When a step is wrong, compare the length of
//! the app's path with the titles: a page is the step of its place in the
//! path.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Shape, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use crate::access::{self, Role};
use crate::controls::look::{control_height, from_start};
use crate::element::ElementKind;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Env;

/// The ring of a step: its width and its height.
const RING: f64 = 30.0;

/// Room between a ring and its title, between two steps at the least, at the
/// row's sides, above and below.
const AFTER_RING: f64 = 10.0;
const BETWEEN: f64 = 24.0;
const SIDE: f64 = 16.0;
const AROUND: f64 = 12.0;

/// The steps of a flow, of which the one at `now` shows as the current one.
#[derive(Clone)]
pub(super) struct StepsKind {
    pub(super) titles: Rc<[Text]>,
    pub(super) now: usize,
}

/// "Step 2 of 4: What", as the reader hears it and a narrow row shows it.
pub(super) fn place(env: &Env, titles: &[Text], now: usize) -> Text {
    let title = titles.get(now).map_or_default(|title| env.text(title));
    Text::message("dukui-steps-place")
        .arg("step", u32::try_from(now + 1).unwrap_or(u32::MAX))
        .arg("count", u32::try_from(titles.len()).unwrap_or(u32::MAX))
        .arg("title", title)
}

impl ElementKind for StepsKind {
    fn name(&self) -> &'static str {
        "steps"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut widget = StepsWidget {
            kind: self.clone(),
            spoken: String::new(),
            titles: Vec::new(),
            narrow: None,
            row: Vec::new(),
        };
        widget.spoken = cx.env.text(&place(cx.env, &self.titles, self.now));
        Box::new(widget)
    }
}

/// One step as laid out: its number, none where it is done, its title, and
/// where its ring starts from the row's start.
struct Step {
    number: Option<Arc<Laid>>,
    title: Arc<Laid>,
    at: f64,
}

struct StepsWidget {
    kind: StepsKind,
    spoken: String,
    titles: Vec<String>,
    /// The one line of a row too narrow for the steps.
    narrow: Option<Arc<Laid>>,
    row: Vec<Step>,
}

impl AnyWidget for StepsWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<StepsKind>() else { return };
        let spoken = cx.env.text(&place(cx.env, &kind.titles, kind.now));
        self.kind = kind.clone();
        if spoken != self.spoken {
            self.spoken = spoken;
            cx.relayout();
            cx.announce(Text::data(&self.spoken));
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size()).max(RING);
        let width = if room.max.width.is_finite() { room.max.width } else { f64::INFINITY };
        self.titles = self.kind.titles.iter().map(|title| cx.env().text(title)).collect();
        let now = self.kind.now;
        self.row.clear();
        self.narrow = None;
        let mut wide = 0.0;
        for (index, title) in self.titles.clone().iter().enumerate() {
            let mut style = TextStyle::body();
            if index == now {
                style = style.weight(Weight::Bold);
            }
            let title = cx.line(title, &style, None);
            let number = (index >= now).then(|| {
                let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
                let number =
                    cx.env().text(&Text::message("dukui-steps-number").arg("step", number));
                cx.line(&number, &style, None)
            });
            let step = RING + AFTER_RING + title.size().width;
            self.row.push(Step { number, title, at: wide });
            wide += step + BETWEEN;
        }
        let needed = 2.0 * SIDE + (wide - BETWEEN).max(0.0);
        let mut size = Size::new(needed, height + 2.0 * AROUND);
        if needed > width {
            self.row.clear();
            let most = Some((width - 2.0 * SIDE).max(0.0));
            self.narrow =
                Some(cx.line(&self.spoken, &TextStyle::body().weight(Weight::Bold), most));
            size.width = width;
        } else if width.is_finite() && self.row.len() > 1 {
            // The steps share the row's room alike.
            let more = (width - needed) / (self.row.len() - 1) as f64;
            for (index, step) in self.row.iter_mut().enumerate() {
                step.at += more * index as f64;
            }
            size.width = width;
        }
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let middle = bounds.top() + bounds.height() / 2.0;
        let line = Rect::new(
            Point::new(bounds.left(), bounds.bottom() - 1.0),
            Size::new(bounds.width(), 1.0),
        );
        painter.fill(&line, cx.color(Token::Border));
        let text = |painter: &mut Painter<'_>, laid: &Laid, x: f64, color| {
            let top = (middle - laid.size().height / 2.0).round();
            laid.paint(painter, Point::new(x, top), color, Antialias::Gray);
        };
        if let Some(narrow) = &self.narrow {
            let x = from_start(bounds, direction, SIDE, narrow.size().width);
            text(painter, narrow, x, cx.color(Token::Text));
            return;
        }
        for (index, step) in self.row.iter().enumerate() {
            let at = SIDE + step.at;
            let ring = Rect::new(
                Point::new(from_start(bounds, direction, at, RING), middle - RING / 2.0),
                Size::new(RING, RING),
            );
            let round = RoundedRect::new(ring.inset(-1.0), RING / 2.0);
            let now = index == self.kind.now;
            if now {
                painter.fill(&round, cx.color(Token::WarnSoft));
            }
            let edge = if now { Token::Warn } else { Token::Muted };
            painter.stroke(
                &round.to_path(),
                cx.color(edge),
                &StrokeStyle::new(if now { 2.0 } else { 1.0 }),
            );
            let ink = cx.color(if index > self.kind.now { Token::Muted } else { Token::Text });
            let center = Point::new(ring.left() + RING / 2.0, middle);
            match &step.number {
                Some(number) => {
                    text(painter, number, center.x - number.size().width / 2.0, ink);
                }
                None => {
                    let mut check = Path::new();
                    check.move_to(Point::new(center.x - 5.0, center.y));
                    check.line_to(Point::new(center.x - 1.5, center.y + 3.5));
                    check.line_to(Point::new(center.x + 5.0, center.y - 3.5));
                    painter.stroke(&check, ink, &StrokeStyle::new(1.75));
                }
            }
            let title_width = step.title.size().width;
            let x = from_start(bounds, direction, at + RING + AFTER_RING, title_width);
            text(painter, &step.title, x, ink);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Status);
        node.set_name(Text::data(&self.spoken));
    }
}
