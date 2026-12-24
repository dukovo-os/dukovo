// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notes where in its window a menu was asked for on something, for a panel
//! that opens over it: a component is not told.

use std::cell::Cell;
use std::sync::{Arc, Mutex, PoisonError};

use dukui::access::{Action, Node};
use dukui::layout::{Point, Rect, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyCode, KeyPhase, LayoutCx, PaintCx,
    PointerButton, PointerPhase, UpdateCx, Widget,
};
use dukui::{Commands, Element};

/// Where a menu was asked for last, as [`asked`] notes it.
#[derive(Clone, Debug, Default)]
pub struct Asked(Arc<Mutex<Option<Point>>>);

impl Asked {
    /// The place in the window, which is forgotten: it is good for the one
    /// menu that was opened there.
    #[must_use]
    pub fn take(&self) -> Option<Point> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn set(&self, at: Point) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(at);
    }
}

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// `element`, on which a press or a key that asks for a menu notes its place
/// in `at`: where the pointer is, or the middle of the element for a key.
/// The menu is put on what this returns, so that the press passes here on
/// its way to it.
pub fn asked<C: Commands>(element: Element<C>, at: &Asked) -> Element<C> {
    Asking::element_with(at.clone(), [element])
}

/// The widget half.
struct Asking {
    asked: Asked,
    /// Where it was drawn.
    bounds: Cell<Rect>,
}

impl<C: Commands> Widget<C> for Asking {
    type Element = Asked;

    fn build(element: &Asked, _cx: &mut BuildCx<'_>) -> Self {
        Asking { asked: element.clone(), bounds: Cell::default() }
    }

    fn update(&mut self, element: &Asked, _cx: &mut UpdateCx<'_>) {
        self.asked = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.bounds.set(cx.bounds());
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let bounds = self.bounds.get();
        match event {
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Secondary) =>
            {
                let at = pointer.position();
                self.asked.set(Point::new(bounds.left() + at.x, bounds.top() + at.y));
            }
            Event::Key(key)
                if key.phase() == KeyPhase::Down
                    && (key.code() == KeyCode::ContextMenu
                        || key.code() == KeyCode::F10 && key.modifiers().shift) =>
            {
                self.asked.set(bounds.center());
            }
            Event::Action(Action::ShowMenu) => self.asked.set(bounds.center()),
            _ => {}
        }
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
