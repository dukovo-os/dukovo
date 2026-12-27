// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu that is higher than its room: how far it is scrolled, and the
//! strips at its ends.
//!
//! A menu has no scroll bar. Where it has more above or below, a strip with
//! an arrow covers that end, and the menu scrolls while the pointer rests on
//! it. A wheel and a touchpad scroll it too, and the keyboard brings the item
//! it moves to into sight (`MenuWidget::reveal`). The strips are the last
//! children of the menu, over its items, so that nobody lights or runs an
//! item under one.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::{Path, Point, Size};
use dukui_tokens::Token;

use super::spec::Link;
use crate::access;
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerPhase, UpdateCx,
};

/// How high a strip is.
pub(super) const STRIP: f64 = 16.0;
/// How far the menu scrolls in a second while the pointer is on a strip:
/// twelve items, slow enough to read them on the way.
const A_SECOND: f64 = 300.0;
/// How long after a step the next one comes.
const STEP: Duration = Duration::from_millis(16);

/// How far a menu is scrolled, and how far it can be.
#[derive(Debug, Default)]
pub(super) struct Rolls {
    at: Cell<f64>,
    most: Cell<f64>,
}

impl Rolls {
    /// Takes that the menu's items are `all` high and its room is `room`, and
    /// gives how far down it is scrolled.
    pub(super) fn fit(&self, all: f64, room: f64) -> f64 {
        self.most.set((all - room).max(0.0));
        self.by(0.0);
        self.at.get()
    }

    /// Scrolls `down` as far as there is more. Returns whether it moved.
    pub(super) fn by(&self, down: f64) -> bool {
        let to = (self.at.get() + down).clamp(0.0, self.most.get());
        self.at.replace(to) != to
    }

    /// Whether there is more below, or above.
    pub(super) fn has_more(&self, below: bool) -> bool {
        if below { self.at.get() < self.most.get() } else { self.at.get() > 0.0 }
    }

    /// Scrolls so that what is from `top` to `bottom` in the menu, which is
    /// `height` high, is in sight and under no strip. Returns whether it
    /// moved.
    pub(super) fn reveal(&self, top: f64, bottom: f64, height: f64) -> bool {
        let (over, under) = (top - STRIP, bottom + STRIP - height);
        if over < 0.0 {
            self.by(over)
        } else if under > 0.0 {
            self.by(under.min(over))
        } else {
            false
        }
    }
}

/// The strips of the menu of `link`, for the top and for the foot.
pub(super) fn strips(link: &Rc<Link>) -> [Element<()>; 2] {
    [false, true].map(|below| {
        let kind = StripKind { below, link: Rc::clone(link) };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).key(("strip", below))
    })
}

#[derive(Clone)]
struct StripKind {
    below: bool,
    link: Rc<Link>,
}

impl ElementKind for StripKind {
    fn name(&self) -> &'static str {
        "menu_strip"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(StripWidget { kind: self.clone(), rolled: None })
    }
}

struct StripWidget {
    kind: StripKind,
    /// When the menu last moved, or the pointer came, while it is here.
    rolled: Option<Duration>,
}

impl AnyWidget for StripWidget {
    fn update(&mut self, element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<StripKind>() {
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(room.max.width, STRIP))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&bounds, cx.color(Token::Pane));
        let middle = bounds.center();
        let point = if self.kind.below { 2.5 } else { -2.5 };
        let mut arrow = Path::new();
        arrow.move_to(Point::new(middle.x - 5.0, middle.y - point));
        arrow.line_to(Point::new(middle.x + 5.0, middle.y - point));
        arrow.line_to(Point::new(middle.x, middle.y + point));
        arrow.close();
        painter.fill(&arrow, cx.color(Token::Text));
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Pointer(pointer) = event else { return Handled::No };
        match pointer.phase() {
            PointerPhase::Leave | PointerPhase::Cancel => self.rolled = None,
            _ => {
                self.kind.link.enter();
                self.rolled.get_or_insert(cx.now());
            }
        }
        // Not a press beside the menu, which would close it.
        Handled::Yes
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn due(&self) -> Option<Duration> {
        self.rolled.map(|rolled| rolled.saturating_add(STEP))
    }

    fn tick(&mut self, now: Duration) -> bool {
        let Some(rolled) = self.rolled.replace(now) else { return false };
        let far = A_SECOND * now.saturating_sub(rolled).as_secs_f64();
        let rolls = self.kind.link.rolls();
        let moved = rolls.by(if self.kind.below { far } else { -far });
        if !rolls.has_more(self.kind.below) {
            // It goes from under the pointer, and is told nothing more.
            self.rolled = None;
        }
        moved
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {
        // The reader reads every item, and brings each into sight itself.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_scrolls_no_further_than_there_is_more() {
        let rolls = Rolls::default();
        assert_eq!(rolls.fit(300.0, 200.0), 0.0);
        assert!(!rolls.has_more(false) && rolls.has_more(true));
        assert!(rolls.by(70.0) && rolls.by(70.0) && !rolls.by(70.0));
        assert!(rolls.has_more(false) && !rolls.has_more(true));
        // Fewer items, or a larger screen.
        assert_eq!(rolls.fit(240.0, 200.0), 40.0);
        assert_eq!(rolls.fit(100.0, 200.0), 0.0);
        assert!(!rolls.has_more(false) && !rolls.has_more(true));
    }

    #[test]
    fn an_item_comes_out_from_under_the_strips() {
        let rolls = Rolls::default();
        rolls.fit(300.0, 200.0);
        assert!(!rolls.reveal(100.0, 125.0, 200.0));
        assert!(rolls.reveal(180.0, 205.0, 200.0));
        assert_eq!(rolls.at.get(), 21.0);
        assert!(rolls.reveal(10.0, 35.0, 200.0));
        assert_eq!(rolls.at.get(), 15.0);
        // The first item has no strip over it.
        assert!(rolls.reveal(-11.0, 14.0, 200.0));
        assert_eq!(rolls.at.get(), 0.0);
    }
}
