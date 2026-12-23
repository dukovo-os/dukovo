// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notes where something is drawn in its window, for a panel that opens
//! over it: a component is not told where its parts lie.

use std::sync::{Arc, Mutex, PoisonError};

use dukui::access::Node;
use dukui::layout::{Point, Rect, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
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
