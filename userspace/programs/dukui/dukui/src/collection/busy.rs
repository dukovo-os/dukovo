// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a busy item says of what is being done to it (`RowState::busy`,
//! section 13.1 of the design): a chip with a turning ring, its words and
//! its button, as "Deleting" with Stop. It lies over the end of a row,
//! which `row.rs` keeps clear of a list's words, or in a grid over the
//! picture of the cell, so that the name under it still shows
//! (`grid/cells.rs`).
//!
//! A chip that has too little room for one line stands in two, and one
//! that has less still leaves its words to the screen reader. If a chip is
//! cut short or covers a name, `Chip::choose` and `over_cell` are where to
//! look.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use crate::access::{self, Action, Role};
use crate::controls::look::{Shown, Touch, from_start, tip_ground, underline};
use crate::controls::progress;
use crate::element::{Act, Element, ElementKind, Kind, Node};
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Env;

use super::state::BusyLook;

/// How much of an item that is faint or busy shows, from 0 to 1.
pub(super) const FAINT: f32 = 0.55;

/// The room of the chip around what it holds, across and down.
const PAD: Size = Size::new(7.0, 2.0);

/// The corners of the chip.
const RADIUS: f64 = 3.0;

/// The room between the ring, the words and the button.
const APART: f64 = 6.0;

/// How wide the ring is.
const RING: f64 = 12.0;

/// The room at each side of the button's label, where a press is on it too.
const BUTTON_PAD: f64 = 5.0;

/// The least width that words cut short still say something in.
const LEAST_WORDS: f64 = 36.0;

/// How far the chip is from the edge of its row or its cell, and from the
/// words beside it.
pub(super) const EDGE: f64 = 4.0;

/// How many steps a turn of the ring has, and how long each shows.
const STEPS: u32 = 12;
const STEP: Duration = Duration::from_millis(75);

/// The chip that says `busy`.
pub(super) fn chip(busy: &BusyLook) -> Rc<Node> {
    let button = busy.button.as_ref().map(|(label, act)| {
        let kind = StopKind { label: label.clone(), act: act.clone() };
        Element::<()>::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
    });
    let kind = ChipKind { words: busy.words.clone() };
    let chip = Element::<()>::new(Kind::Widget(Rc::new(kind)), button.into_iter().collect(), false);
    chip.node
}

/// Where a chip of size `chip` lies in a cell of size `cell`, whose first
/// words are at `name`: over the middle of what is above the name where
/// that is tall enough for it, else at the end of the cell, across from
/// the corner reading starts at.
pub(super) fn over_cell(cell: Size, chip: Size, name: Option<Rect>) -> Point {
    let above = name.map_or(cell.height, |name| name.top());
    if above >= chip.height {
        let (x, y) = (cell.width - chip.width, above - chip.height);
        return Point::new((x / 2.0).max(0.0).round(), (y / 2.0).round());
    }
    let x = (cell.width - chip.width - EDGE).max(0.0);
    Point::new(x, ((cell.height - chip.height) / 2.0).max(0.0).round())
}

/// The room a chip may take in a cell of size `cell`, whose first words are
/// at `name`: what is above them, or where that is less than a line, the
/// height of the cell.
pub(super) fn room_in_cell(cell: Size, name: Option<Rect>, line: f64) -> Size {
    let above = name.map_or(cell.height, |name| name.top());
    let height = if above >= line { above } else { cell.height };
    Size::new((cell.width - 2.0 * EDGE).max(0.0), height)
}

#[derive(Clone)]
struct ChipKind {
    words: Text,
}

impl ElementKind for ChipKind {
    fn name(&self) -> &'static str {
        "busy_chip"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Chip {
            words: self.words.clone(),
            said: cx.env.text(&self.words),
            laid: None,
            stands: Stands::InLine,
            line: 0.0,
            turned: 0,
            next: Duration::ZERO,
        })
    }
}

/// How the parts of a chip stand, by the room it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    /// The ring, the words and the button in one line.
    InLine,
    /// The words over the ring and the button.
    InTwo,
    /// The ring and the button, with no words.
    Bare,
}

struct Chip {
    words: Text,
    said: String,
    laid: Option<Arc<Laid>>,
    stands: Stands,
    /// How tall a line of it is.
    line: f64,
    /// How many steps the ring has turned.
    turned: u32,
    next: Duration,
}

/// How wide the ring and a button of width `button` are together.
fn ring_and(button: Option<f64>) -> f64 {
    RING + button.map_or(0.0, |button| APART - BUTTON_PAD + button)
}

impl Chip {
    /// How the parts stand in `room`, and the width they take, for `words`
    /// wide words.
    fn choose(room: Size, line: f64, words: f64, button: Option<f64>) -> (Stands, f64) {
        let most = (room.width - 2.0 * PAD.width).max(0.0);
        let rest = ring_and(button);
        let in_line = rest + APART + words;
        let in_two = words.max(rest);
        if in_line <= most {
            (Stands::InLine, in_line)
        } else if in_two <= most && 2.0 * line + 2.0 * PAD.height <= room.height {
            (Stands::InTwo, in_two)
        } else if most - rest - APART >= LEAST_WORDS {
            (Stands::InLine, most)
        } else {
            (Stands::Bare, rest.min(most))
        }
    }
}

impl AnyWidget for Chip {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ChipKind>() else { return };
        let said = cx.env.text(&kind.words);
        if said != self.said {
            (self.words, self.said) = (kind.words.clone(), said);
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let style = TextStyle::caption();
        let whole = cx.line(&self.said, &style, None);
        let loose = Constraints::loose(Size::new(room.max.width, f64::INFINITY));
        let button = (cx.len() > 0).then(|| cx.measure(0, loose));
        let wide = button.map(|button| button.width);
        self.line = button.map_or(0.0, |button| button.height).max(whole.size().height).max(RING);
        let (stands, width) = Chip::choose(room.max, self.line, whole.size().width.ceil(), wide);
        self.stands = stands;
        let left = width - ring_and(wide) - APART;
        self.laid = match stands {
            Stands::Bare => None,
            Stands::InLine if left < whole.size().width => {
                Some(cx.line(&self.said, &style, Some(left)))
            }
            Stands::InLine | Stands::InTwo => Some(whole),
        };
        let lines = if stands == Stands::InTwo { 2.0 } else { 1.0 };
        let height = (lines * self.line + 2.0 * PAD.height).min(room.max.height);
        let size = Size::new(width + 2.0 * PAD.width, height);
        if let Some(button) = button {
            let start = match stands {
                Stands::InTwo => PAD.width + (width + ring_and(wide)) / 2.0 - button.width,
                Stands::InLine | Stands::Bare => size.width - PAD.width - button.width,
            };
            let top = height - (height - lines * self.line) / 2.0 - self.line;
            let tall = Size::new(button.width, self.line);
            let tall = cx.measure(0, Constraints { min: tall, max: tall });
            cx.place(0, Point::new(start, top.round()), tall);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        tip_ground(cx, painter, bounds, RADIUS);
        let lines = if self.stands == Stands::InTwo { 2.0 } else { 1.0 };
        let first = bounds.top() + ((bounds.height() - lines * self.line) / 2.0).round();
        let button = cx.child_place(0).map(|place| place.width());
        let ring = match self.stands {
            Stands::InTwo => ((bounds.width() - ring_and(button)) / 2.0).round(),
            Stands::InLine | Stands::Bare => PAD.width,
        };
        let last = first + (lines - 1.0) * self.line;
        let corner = Point::new(
            from_start(bounds, cx.direction(), ring, RING),
            last + ((self.line - RING) / 2.0).round(),
        );
        let turned = f64::from(self.turned) / f64::from(STEPS);
        progress::paint_ring(cx, painter, Rect::new(corner, Size::new(RING, RING)), turned);
        if let Some(laid) = &self.laid {
            let words = laid.size();
            let start = match self.stands {
                Stands::InTwo => (bounds.width() - words.width) / 2.0,
                Stands::InLine | Stands::Bare => PAD.width + RING + APART,
            };
            let x = from_start(bounds, cx.direction(), start.round(), words.width);
            let at = Point::new(x, first + ((self.line - words.height) / 2.0).round());
            laid.paint(painter, at, cx.color(Token::Text), Antialias::Gray);
        }
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Label);
        node.set_name(self.words.clone());
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn due(&self) -> Option<Duration> {
        Some(self.next)
    }

    fn tick(&mut self, now: Duration) -> bool {
        self.next = now + STEP;
        self.turned = (self.turned + 1) % STEPS;
        true
    }
}

/// The button of a busy item, a word that acts: it has the command's own
/// label from the app, which a row has no room to say in full ("Stop"
/// beside "Deleting").
#[derive(Clone)]
struct StopKind {
    label: Text,
    act: Act,
}

impl ElementKind for StopKind {
    fn name(&self) -> &'static str {
        "busy_button"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut stop = Stop {
            kind: self.clone(),
            said: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            laid: None,
        };
        stop.read(cx.env);
        Box::new(stop)
    }
}

struct Stop {
    kind: StopKind,
    said: String,
    shown: Shown,
    touch: Touch,
    laid: Option<Arc<Laid>>,
}

impl Stop {
    /// What the window says of the button's label and its command.
    fn read(&mut self, env: &Env) {
        self.said = env.text(&self.kind.label);
        self.shown = Shown::of(env, &self.kind.act);
    }
}

impl AnyWidget for Stop {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<StopKind>() else { return };
        self.kind = kind.clone();
        let (said, available) = (std::mem::take(&mut self.said), self.shown.available);
        self.read(cx.env);
        if said != self.said {
            cx.relayout();
        }
        if available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let laid = cx.line(&self.said, &TextStyle::caption().weight(Weight::Bold), None);
        let size = Size::new(laid.size().width.ceil() + 2.0 * BUTTON_PAD, laid.size().height);
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let (bounds, Some(laid)) = (cx.bounds(), &self.laid) else { return };
        let touched = self.shown.available && (self.touch.hovered || self.touch.pressed);
        let ink = cx.color(match (self.shown.available, touched) {
            (false, _) => Token::Muted,
            (true, true) => Token::LinkHover,
            (true, false) => Token::Link,
        });
        let top = ((bounds.height() - laid.size().height) / 2.0).round();
        let at = Point::new(bounds.left() + BUTTON_PAD, bounds.top() + top);
        laid.paint(painter, at, ink, Antialias::Gray);
        if touched {
            underline(painter, laid, at, 0..self.said.len(), ink);
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.shown.available {
            cx.send(self.kind.act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(self.kind.label.clone());
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: f64 = 16.0;

    fn stands(width: f64, height: f64) -> (Stands, f64) {
        Chip::choose(Size::new(width, height), LINE, 50.0, Some(36.0))
    }

    #[test]
    fn a_chip_stands_in_a_line_in_two_or_bare_by_its_room() {
        // The ring, the words and the button with the room between them.
        let whole = 12.0 + 6.0 + 50.0 + 1.0 + 36.0;
        assert_eq!(stands(300.0, 20.0), (Stands::InLine, whole));
        assert_eq!(stands(whole + 14.0, 20.0), (Stands::InLine, whole), "with its own room");
        assert_eq!(stands(80.0, 60.0), (Stands::InTwo, 50.0));
        assert_eq!(stands(80.0, 20.0), (Stands::Bare, 49.0), "too low for two lines");
        assert_eq!(stands(110.0, 20.0), (Stands::InLine, 96.0), "the words are cut short");
        assert_eq!(stands(40.0, 60.0), (Stands::Bare, 26.0), "never wider than its room");
    }

    #[test]
    fn a_chip_lies_over_the_picture_of_a_cell_or_at_its_end() {
        let chip = Size::new(60.0, 20.0);
        let at = |x: f64, y: f64| Some(Rect::new(Point::new(x, y), Size::new(40.0, 16.0)));
        let icon = Size::new(100.0, 120.0);
        assert_eq!(over_cell(icon, chip, at(30.0, 100.0)), Point::new(20.0, 40.0));
        let tile = Size::new(200.0, 48.0);
        assert_eq!(over_cell(tile, chip, at(56.0, 2.0)), Point::new(136.0, 14.0));
        assert_eq!(room_in_cell(icon, at(30.0, 100.0), 20.0), Size::new(92.0, 100.0));
        assert_eq!(room_in_cell(tile, at(56.0, 2.0), 20.0), Size::new(192.0, 48.0));
    }
}
