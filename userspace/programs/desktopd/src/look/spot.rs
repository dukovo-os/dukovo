// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notes where something is drawn in its window, or where a menu was asked
//! for on it, for a panel that opens over it: a component is told neither.

use std::sync::{Arc, Mutex, PoisonError};

use dukui::access::{Action, Node};
use dukui::layout::{Point, Rect, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyCode, KeyPhase, LayoutCx, PaintCx,
    PointerButton, PointerPhase, UpdateCx, Widget,
};
use dukui::{Commands, Element};

/// Where something was drawn, as [`spot`] notes it.
#[derive(Clone, Debug, Default)]
pub struct Place(Arc<Mutex<Rect>>);

impl Place {
    /// The room it took in its window, or none before it was drawn.
    #[must_use]
    pub fn get(&self) -> Rect {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PartialEq for Place {
    fn eq(&self, other: &Place) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// `element`, whose place in its window `at` holds once it was drawn.
pub fn spot<C: Commands>(element: Element<C>, at: &Place) -> Element<C> {
    Spot::element_with(at.clone(), [element])
}

/// The widget half.
struct Spot(Place);

impl<C: Commands> Widget<C> for Spot {
    type Element = Place;

    fn build(element: &Place, _cx: &mut BuildCx<'_>) -> Self {
        Spot(element.clone())
    }

    fn update(&mut self, element: &Place, _cx: &mut UpdateCx<'_>) {
        self.0 = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) = cx.bounds();
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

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
    bounds: Place,
}

impl<C: Commands> Widget<C> for Asking {
    type Element = Asked;

    fn build(element: &Asked, _cx: &mut BuildCx<'_>) -> Self {
        Asking { asked: element.clone(), bounds: Place::default() }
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
        *self.bounds.0.lock().unwrap_or_else(PoisonError::into_inner) = cx.bounds();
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
