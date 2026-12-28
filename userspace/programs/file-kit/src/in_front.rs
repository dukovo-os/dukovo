// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the keyboard is, for a window with files in it: whether a menu or a
//! dialog is open in front, and whether a part of the window has it.
//!
//! What is open in front is about the files that are chosen beneath, so files
//! that arrive there meanwhile leave the choice alone. And a key that does
//! something with files does nothing with them from another part.

use dukui::access::Node;
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement};

/// What it says, built with [`in_front`].
#[derive(Clone, Debug, PartialEq)]
pub struct InFront<C> {
    opened: C,
    closed: C,
    /// Whether it stands around a part of the window.
    has_part: bool,
}

/// A part of a window that shows nothing. It sends `opened` as a menu or a
/// dialog opens in front of the window, and `closed` once none is there.
pub fn in_front<C: Commands>(opened: C, closed: C) -> Element<C> {
    <Hears<C> as Widget<C>>::element(InFront { opened, closed, has_part: false })
}

/// `part` of a window. It sends `came` as the keyboard comes into it, or as
/// something opens in front of the window, and `left` once neither is so.
pub fn with_keyboard<C: Commands>(part: impl IntoElement<C>, came: C, left: C) -> Element<C> {
    let says = InFront { opened: came, closed: left, has_part: true };
    <Hears<C> as Widget<C>>::element_with(says, [part.into_element()])
}

struct Hears<C> {
    says: InFront<C>,
    is_open: bool,
}

impl<C: Commands> Widget<C> for Hears<C> {
    type Element = InFront<C>;

    fn build(element: &InFront<C>, _cx: &mut BuildCx<'_>) -> Self {
        Hears { says: element.clone(), is_open: false }
    }

    fn update(&mut self, element: &InFront<C>, _cx: &mut UpdateCx<'_>) {
        self.says.clone_from(element);
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if !self.says.has_part {
            return room.fit(Size::default());
        }
        let size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.says.has_part {
            cx.paint_child(0, painter);
        }
    }

    // The focus is told to what overhears, for the part in it and for what is
    // in front of the window.
    fn overhears(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        if let Event::Focus(is_open) = event
            && *is_open != self.is_open
        {
            self.is_open = *is_open;
            let says = if self.is_open { &self.says.opened } else { &self.says.closed };
            cx.send(says.clone());
        }
        Handled::No
    }

    // It is nothing to a reader.
    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
