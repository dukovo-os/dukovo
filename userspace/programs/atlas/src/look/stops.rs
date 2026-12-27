// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A line with a dot for each moment that a folder can be seen at, from the
//! oldest to now. A press on a dot goes there, and so do the arrow keys from
//! the one that shows.

use dukui::access::{Action, Node, Role};
use dukui::layout::{Circle, Point, Rect, Size};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, KeyCode, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx, Widget,
};

use super::past::amber;

/// How large the dots are across, in points: any, the one that shows, and
/// now.
const DOT: f64 = 5.0;
const SHOWN: f64 = 11.0;
const NOW: f64 = 7.0;
/// How high the row of the dots is, which is what the pointer hits.
const ROW: f64 = 14.0;
/// The least room between two words under the line.
const APART: f64 = 8.0;
/// How far the ends of the line are from the edges.
const END: f64 = SHOWN / 2.0;

/// One dot.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop<C> {
    /// The moment, in words.
    pub name: Text,
    /// What goes there.
    pub command: C,
    /// What stands under it, if anything does.
    pub below: Option<Text>,
}

/// What the line has.
#[derive(Clone, Debug, PartialEq)]
pub struct Stops<C> {
    /// What the screen reader calls it.
    pub name: Text,
    /// The dots, the oldest first and now last.
    pub all: Vec<Stop<C>>,
    /// Which one shows.
    pub at: usize,
}

/// The line `stops`.
pub fn stops<C: Commands>(stops: Stops<C>) -> Element<C> {
    let last = stops.all.len().saturating_sub(1);
    let words = stops.all.iter().enumerate().filter_map(|(at, stop)| {
        let words = text(stop.below.clone()?).caption().single_line();
        Some(if at == last { words.link() } else { words }.into_element())
    });
    let words: Vec<_> = words.collect();
    <Line<C> as Widget<C>>::element_with(stops, words).read_as_one().own_focus_ring()
}

struct Line<C> {
    stops: Stops<C>,
    size: Size,
    /// The words that have room, of those under the line.
    shown: Vec<bool>,
    /// The dot under the pointer.
    hovered: Option<usize>,
}

impl<C: Commands> Line<C> {
    fn last(&self) -> usize {
        self.stops.all.len().saturating_sub(1)
    }

    /// How far the middle of the dot `at` is from the edge that the line
    /// begins at.
    fn along(&self, at: usize) -> f64 {
        let whole = (self.size.width - 2.0 * END).max(0.0);
        END + whole * at as f64 / self.last().max(1) as f64
    }

    /// The same from the left edge.
    fn across(&self, at: usize, direction: Direction) -> f64 {
        match direction {
            Direction::LeftToRight => self.along(at),
            Direction::RightToLeft => self.size.width - self.along(at),
        }
    }

    /// The dot nearest to `at`, if that is on their row.
    fn nearest(&self, at: Point, direction: Direction) -> Option<usize> {
        if !(0.0..ROW).contains(&at.y) || !(0.0..self.size.width).contains(&at.x) {
            return None;
        }
        let far = |stop: &usize| (self.across(*stop, direction) - at.x).abs();
        (0..self.stops.all.len()).min_by(|one, other| far(one).total_cmp(&far(other)))
    }

    fn go(&self, to: usize, cx: &mut EventCx<'_, C>) {
        if to != self.stops.at
            && let Some(stop) = self.stops.all.get(to)
        {
            cx.send(stop.command.clone());
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent) -> Handled {
        let under = self.nearest(pointer.position(), cx.direction());
        match pointer.phase() {
            PointerPhase::Down => {
                if !matches!(pointer.button(), Some(PointerButton::Primary) | None) {
                    return Handled::No;
                }
                let Some(at) = under else { return Handled::No };
                self.go(at, cx);
            }
            PointerPhase::Enter | PointerPhase::Move | PointerPhase::Leave => {
                let under = under.filter(|_| pointer.phase() != PointerPhase::Leave);
                if self.hovered != under {
                    self.hovered = under;
                    cx.repaint();
                }
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn key(&self, cx: &mut EventCx<'_, C>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        if key.phase() == KeyPhase::Up || held.control || held.shift || held.alt || held.logo {
            return Handled::No;
        }
        let is_forward = cx.direction() == Direction::LeftToRight;
        let to = match key.code() {
            KeyCode::ArrowLeft => self.beside(!is_forward),
            KeyCode::ArrowRight => self.beside(is_forward),
            KeyCode::ArrowDown => self.beside(false),
            KeyCode::ArrowUp => self.beside(true),
            KeyCode::Home => 0,
            KeyCode::End => self.last(),
            _ => return Handled::No,
        };
        self.go(to, cx);
        Handled::Yes
    }

    /// The dot beside the one that shows, toward now or away from it.
    fn beside(&self, toward_now: bool) -> usize {
        let at = self.stops.at;
        if toward_now { (at + 1).min(self.last()) } else { at.saturating_sub(1) }
    }
}

impl<C: Commands> Widget<C> for Line<C> {
    type Element = Stops<C>;

    fn build(stops: &Stops<C>, _cx: &mut BuildCx<'_>) -> Self {
        Line { stops: stops.clone(), size: Size::default(), shown: Vec::new(), hovered: None }
    }

    fn update(&mut self, stops: &Stops<C>, cx: &mut UpdateCx<'_>) {
        if self.stops != *stops {
            self.stops = stops.clone();
            self.hovered = None;
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        self.size = Size::new(width, ROW);
        let below = |(at, stop): (usize, &Stop<C>)| stop.below.is_some().then_some(at);
        let named: Vec<usize> = self.stops.all.iter().enumerate().filter_map(below).collect();
        let sizes: Vec<Size> =
            (0..named.len()).map(|child| cx.layout_child(child, room.loosen())).collect();
        // From now on back, as the latest matter most.
        let mut free = width;
        self.shown = vec![false; named.len()];
        for (child, (&at, size)) in named.iter().zip(&sizes).enumerate().rev() {
            let middle = self.along(at);
            let from = if at == self.last() { middle + NOW / 2.0 - size.width } else { middle };
            let from = (from - DOT / 2.0).max(0.0);
            self.shown[child] = from + size.width <= free;
            if self.shown[child] {
                free = from - APART;
            }
            // Which is mirrored where words run from right to left.
            cx.place_child(child, Point::new(from, ROW));
        }
        let words = sizes.iter().map(|size| size.height).fold(0.0, f64::max);
        room.fit(Size::new(width, ROW + words))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let middle = bounds.top() + ROW / 2.0;
        let line = Rect::new(
            Point::new(bounds.left() + END, middle - 1.0),
            Size::new((bounds.width() - 2.0 * END).max(0.0), 2.0),
        );
        painter.fill(&line, cx.color(Token::Border));
        for at in 0..self.stops.all.len() {
            let is_hovered = self.hovered == Some(at);
            let (wide, color) = if at == self.stops.at {
                (SHOWN, amber(cx))
            } else if at == self.last() {
                (if is_hovered { SHOWN } else { NOW }, now(cx))
            } else if is_hovered {
                (NOW, cx.color(Token::Text))
            } else {
                (DOT, cx.color(Token::Muted))
            };
            let center = Point::new(bounds.left() + self.across(at, direction), middle);
            painter.fill(&Circle::new(center, wide / 2.0), color);
        }
        for (child, is_shown) in self.shown.iter().enumerate() {
            if *is_shown {
                cx.paint_child(child, painter);
            }
        }
        if cx.ringed() {
            let row = Rect::new(bounds.origin, Size::new(bounds.width(), ROW));
            cx.focus_ring(painter, &row);
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(Action::Increment) => {
                self.go(self.beside(true), cx);
                Handled::Yes
            }
            Event::Action(Action::Decrement) => {
                self.go(self.beside(false), cx);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Slider);
        node.set_name(self.stops.name.clone());
        node.set_value(self.stops.at as f64, 0.0..=self.last() as f64);
        if let Some(stop) = self.stops.all.get(self.stops.at) {
            node.set_value_text(stop.name.clone());
        }
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
    }
}

/// The color of now.
fn now(cx: &PaintCx<'_>) -> Color {
    match cx.scheme() {
        Scheme::Dark => Color::hex("#8cc8ff"),
        _ => cx.color(Token::Accent),
    }
}
