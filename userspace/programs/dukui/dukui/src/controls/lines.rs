// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `line_box([box_line(words)..])`: lines in one box with a hairline between
//! two, whose parts stand in columns that line up: an icon, the words, what
//! is beside them and what is at the end.
//!
//! [`columns`] decides where each part goes, from sizes alone: beside the
//! words while there is room, else under them. The widget lays the parts
//! out by it and draws the box. A line with `.on_choose(..)` can be pressed
//! wherever no control of its own is; the keyboard and the screen reader
//! find it as a [`LineKind`], which lies under the line's parts and has the
//! line's size, and the pointer's presses come to the box, as they do from
//! words. The up and down arrows move from such a line to the one above or
//! below it, past the controls of the lines, which Tab goes through.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use self::columns::{Line, Plan, plan};
use super::look::{Shown, Touch, same_act, two_stops};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::key::ElementKey;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, PointerButton, PointerPhase, UpdateCx,
};

mod columns;
#[cfg(all(test, feature = "testing"))]
mod tests;

/// How far the focus ring of a line keeps from the line's edges.
const RING: f64 = 1.0;

/// One line of a [`line_box`], as [`box_line`] makes it.
pub struct BoxLine<C> {
    before: Option<Element<C>>,
    icon: Option<Element<C>>,
    words: Element<C>,
    beside: Vec<Element<C>>,
    end: Option<Element<C>>,
    chosen: bool,
    act: Option<Act>,
    key: Option<ElementKey>,
}

/// A line of a [`line_box`] that says `words`: a `text(..)`, or a `col!` of a
/// name and a caption under it.
pub fn box_line<C>(words: impl IntoElement<C>) -> BoxLine<C> {
    BoxLine {
        before: None,
        icon: None,
        words: words.into_element(),
        beside: Vec::new(),
        end: None,
        chosen: false,
        act: None,
        key: None,
    }
}

impl<C> BoxLine<C> {
    /// Puts `element` before the icon, in a column of its own: the time of
    /// something that was done.
    #[must_use]
    pub fn before(mut self, element: impl IntoElement<C>) -> BoxLine<C> {
        self.before = Some(element.into_element());
        self
    }

    /// Puts `picture` at the line's start, 20 pixels across: a
    /// `decorative(..)` icon or an app's own.
    #[must_use]
    pub fn icon(mut self, picture: impl IntoElement<C>) -> BoxLine<C> {
        self.icon = Some(picture.into_element());
        self
    }

    /// Puts `element` in the next column after the words: who, when, how
    /// often, or a control. A line with nothing in a column has an
    /// `Element::empty()` there. Where the box is too narrow the columns
    /// stand under the words, side by side as far as they fit.
    #[must_use]
    pub fn beside(mut self, element: impl IntoElement<C>) -> BoxLine<C> {
        self.beside.push(element.into_element());
        self
    }

    /// Puts `element` at the line's end: its button, or a check box.
    #[must_use]
    pub fn at_end(mut self, element: impl IntoElement<C>) -> BoxLine<C> {
        self.end = Some(element.into_element());
        self
    }

    /// Shows the line on the selection: the one that the rest of the page is
    /// about, or the one that Enter opens.
    #[must_use]
    pub fn chosen(mut self, chosen: bool) -> BoxLine<C> {
        self.chosen = chosen;
        self
    }

    /// Sends `command` when the line is pressed beside its own controls, and
    /// with Enter and Space. The line is named by the command's label.
    #[must_use]
    pub fn on_choose<G: Commands>(mut self, command: G) -> BoxLine<C>
    where
        C: Uses<G>,
    {
        self.act = Some(Act::new(Rc::new(command), <C as Uses<G>>::route()));
        self
    }

    /// Keys the line among the others, so what its controls keep, and the
    /// focus, follow it when lines come and go.
    #[must_use]
    pub fn key<K>(mut self, key: K) -> BoxLine<C>
    where
        K: std::hash::Hash + Eq + std::fmt::Debug + 'static,
    {
        self.key = Some(ElementKey::new(key));
        self
    }
}

/// Lines in a box, as [`line_box`] makes them.
pub struct LineBox<C> {
    lines: Vec<BoxLine<C>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows `lines` in one box with a hairline between two. What they show
/// lines up: each column is as wide as the widest thing in it, and the words
/// have the rest.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view([name, used]: [Text; 2], picture: Element<()>, allow: Element<()>) -> Element<()> {
/// line_box([box_line(text(name)).icon(picture).beside(text(used).caption()).at_end(allow)])
/// .into_element()
/// # }
/// ```
#[track_caller]
pub fn line_box<C>(lines: impl IntoIterator<Item = BoxLine<C>>) -> LineBox<C> {
    LineBox { lines: lines.into_iter().collect(), made: MadeAt::here() }
}

/// A part of a line, for the key of its child.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Line,
    Before,
    Icon,
    Words,
    Beside(usize),
    End,
}

impl<C> IntoElement<C> for LineBox<C> {
    fn into_element(self) -> Element<C> {
        let mut children: Vec<Element<C>> = Vec::new();
        let mut lines = Vec::new();
        let chosen: Vec<usize> = grounds(&self.lines);
        let mut met: usize = 0;
        for (at, line) in self.lines.into_iter().enumerate() {
            let key = line.key.unwrap_or_else(|| ElementKey::new(at));
            let mut add = |part: Part, element: Element<C>| {
                children.push(element.key((key.clone(), part)));
                children.len() - 1
            };
            let look = Look { chosen: line.chosen, act: line.act.clone() };
            let ground = line.act.map(|act| {
                let above = met.checked_sub(1).map(|above| chosen[above]);
                let below = chosen.get(met + 1).copied();
                met += 1;
                let kind = LineKind { act, chosen: line.chosen, above, below };
                add(Part::Line, Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false))
            });
            let before = line.before.map(|element| add(Part::Before, element));
            let icon = line.icon.map(|element| add(Part::Icon, element));
            let words = add(Part::Words, line.words);
            let beside = line.beside.into_iter().enumerate();
            let beside = beside.map(|(at, element)| add(Part::Beside(at), element)).collect();
            let end = line.end.map(|element| add(Part::End, element));
            lines.push((Line { ground, before, icon, words, beside, end }, look));
        }
        Element::new(Kind::Widget(Rc::new(BoxKind { lines })), children, true).made(self.made)
    }
}

/// Where among the box's children the lines are that can be chosen.
fn grounds<C>(lines: &[BoxLine<C>]) -> Vec<usize> {
    let mut first = 0;
    let mut grounds = Vec::new();
    for line in lines {
        let parts = [line.act.is_some(), line.before.is_some(), line.icon.is_some()];
        let parts = parts.into_iter().filter(|&is| is).count();
        if line.act.is_some() {
            grounds.push(first);
        }
        first += parts + 1 + line.beside.len() + usize::from(line.end.is_some());
    }
    grounds
}

/// How a line looks and what a press on it does.
#[derive(Clone)]
struct Look {
    chosen: bool,
    act: Option<Act>,
}

#[derive(Clone)]
struct BoxKind {
    lines: Vec<(Line, Look)>,
}

impl ElementKind for BoxKind {
    fn name(&self) -> &'static str {
        "line_box"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut widget = LinesWidget {
            kind: self.clone(),
            plan: Plan::default(),
            can: Vec::new(),
            touch: Touch::default(),
            under: None,
        };
        widget.read(cx.env);
        Box::new(widget)
    }
}

struct LinesWidget {
    kind: BoxKind,
    plan: Plan,
    /// Whether each line can be chosen now.
    can: Vec<bool>,
    touch: Touch,
    /// The line that the pointer is over, or was pressed on.
    under: Option<usize>,
}

impl LinesWidget {
    fn read(&mut self, env: &crate::window_tree::env::Env) {
        let can = |act: &Act| Shown::of(env, act).available;
        self.can =
            self.kind.lines.iter().map(|(_, look)| look.act.as_ref().is_some_and(can)).collect();
    }

    /// Where the line `at` is in the box.
    fn line(&self, at: usize, bounds: Rect) -> Option<Rect> {
        let (top, height) = *self.plan.lines.get(at)?;
        let corner = Point::new(bounds.left(), bounds.top() + top);
        Some(Rect::new(corner, Size::new(bounds.width(), height)))
    }

    /// The line at `down` from the top of the box that can be chosen.
    fn line_at(&self, down: f64) -> Option<usize> {
        let at = self
            .plan
            .lines
            .iter()
            .position(|&(top, height)| (top..top + height).contains(&down))?;
        self.can.get(at).is_some_and(|can| *can).then_some(at)
    }
}

impl AnyWidget for LinesWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<BoxKind>() else { return };
        let parts = |kind: &BoxKind| -> Vec<Line> {
            kind.lines.iter().map(|(line, _)| line.clone()).collect()
        };
        let reshaped = parts(kind) != parts(&self.kind);
        let chosen = |kind: &BoxKind| -> Vec<bool> {
            kind.lines.iter().map(|(_, look)| look.chosen).collect()
        };
        let turned = chosen(kind) != chosen(&self.kind);
        self.kind = kind.clone();
        self.read(cx.env);
        if reshaped {
            (self.touch, self.under) = (Touch::default(), None);
            cx.relayout();
        } else if turned {
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let lines: Vec<&Line> = self.kind.lines.iter().map(|(line, _)| line).collect();
        let plan = plan(&lines, room.max.width, &mut |part, room| cx.measure(part, room));
        for &(part, at, size) in &plan.parts {
            cx.place(part, at, size);
        }
        for (line, &(top, height)) in lines.iter().zip(&plan.lines) {
            if let Some(ground) = line.ground {
                let size = Size::new((plan.width - 2.0 * RING).max(0.0), height - 2.0 * RING);
                let size = cx.measure(ground, Constraints::tight(size));
                cx.place(ground, Point::new(RING, top + RING), size);
            }
        }
        let size = room.fit(Size::new(plan.width, plan.height));
        self.plan = plan;
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let outline = RoundedRect::new(bounds, cx.token_size("corner.balloon"));
        painter.fill(&outline, ground(cx));
        let hovered = self.under.filter(|_| self.touch.hovered);
        painter.clip(&outline, |painter| {
            for (at, (_, look)) in self.kind.lines.iter().enumerate() {
                let Some(place) = self.line(at, bounds) else { continue };
                let names = match (look.chosen, hovered == Some(at)) {
                    (true, _) => Some(("item.selected.1", "item.selected.2")),
                    (false, true) => Some(("item.hover.1", "item.hover.2")),
                    (false, false) => None,
                };
                if let Some((top, bottom)) = names {
                    let (top, bottom) = (cx.color_named(top), cx.color_named(bottom));
                    painter.fill(&place, two_stops(&place, top, bottom));
                }
                if at > 0 {
                    let corner = Point::new(bounds.left(), place.top() - 1.0);
                    let rule = Rect::new(corner, Size::new(bounds.width(), 1.0));
                    painter.fill(&rule, cx.color(Token::Border));
                }
            }
        });
        paint_edge(cx, painter, bounds);
        for (line, look) in &self.kind.lines {
            for part in line.parts() {
                cx.paint_child_of_item(part, look.chosen, painter);
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Pointer(pointer) = event else { return Handled::No };
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let at = self.line_at(pointer.position().y);
        let moved = at != self.under;
        if moved {
            // A press that leaves its line presses nothing.
            self.touch = Touch::default();
            self.under = at;
            cx.repaint();
        }
        if at.is_none() && pointer.phase() != PointerPhase::Leave {
            return Handled::No;
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated
            && let Some(act) = at.and_then(|at| self.kind.lines[at].1.act.clone())
        {
            cx.send(act);
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
    }
}

/// The color that a box is filled with, a list's or one of lines.
fn ground(cx: &PaintCx<'_>) -> dukui_render::color::Color {
    cx.color(if cx.high_contrast() { Token::Background } else { Token::Pane })
}

/// Draws the line around a box over what is in it.
fn paint_edge(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    let wide = if cx.high_contrast() { 2.0 } else { 1.0 };
    let edge = RoundedRect::new(bounds.inset(wide / 2.0), cx.token_size("corner.balloon"));
    painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(wide));
}

/// Draws a box in `bounds`, which lies flat on the page: that of a listed
/// choice.
pub(crate) fn paint_ground(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    painter.fill(&RoundedRect::new(bounds, cx.token_size("corner.balloon")), ground(cx));
    paint_edge(cx, painter, bounds);
}

/// A line that can be chosen, for the keyboard and the screen reader.
#[derive(Clone)]
struct LineKind {
    act: Act,
    chosen: bool,
    /// Where among the box's children the next such line above it is, and the
    /// next one below.
    above: Option<usize>,
    below: Option<usize>,
}

impl ElementKind for LineKind {
    fn name(&self) -> &'static str {
        "box_line"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(LineWidget { kind: self.clone(), shown: Shown::of(cx.env, &self.act) })
    }
}

struct LineWidget {
    kind: LineKind,
    shown: Shown,
}

impl AnyWidget for LineWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<LineKind>() else { return };
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        let changed = kind.chosen != self.kind.chosen || !same_act(&kind.act, &self.kind.act);
        self.kind = kind.clone();
        self.shown = Shown::of(cx.env, &self.kind.act);
        if changed || available != self.shown.available || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(0.0, 0.0))
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        // The box answers the pointer for the whole line.
        if matches!(event, Event::Pointer(_)) {
            return Handled::No;
        }
        if let Event::Key(key) = event
            && matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat)
            && let held = key.modifiers()
            && !(held.control || held.alt || held.logo || held.shift)
            && let Key::Named(named @ (Named::Up | Named::Down)) = key.key()
        {
            let next = if *named == Named::Up { self.kind.above } else { self.kind.below };
            let Some(next) = next else { return Handled::No };
            cx.focus_sibling(next);
            return Handled::Yes;
        }
        match Touch::default().event(event, cx.size()) {
            Some(touched) if touched.activated && self.shown.available => {
                cx.send(self.kind.act.clone());
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_command(&*self.kind.act.command);
        if self.kind.chosen {
            node.set_state(State::Selected);
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}
