// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a banner hears of the person: that the pointer is over it or the
//! keyboard in it, whatever in it that is, and a swipe to a side.

use dukui::access::Node;
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, PointerPhase,
    UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement};

/// How far a drag to a side is a swipe.
pub(super) const SWIPE: f64 = 60.0;

/// What is sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Watch<C> {
    /// The pointer came over it, or the keyboard into it.
    pub held: C,
    /// Neither is there any more.
    pub left: C,
    /// It was swiped, on what takes no press of its own.
    pub swiped: C,
}

/// `child`, watched as `watch` says.
pub fn held<V: Commands>(watch: Watch<V>, child: impl IntoElement<V>) -> Element<V> {
    <Held<V> as Widget<V>>::element_with(watch, [child.into_element()])
}

/// The widget half.
struct Held<C> {
    watch: Watch<C>,
    /// The pointer is over it, and the keyboard in it.
    by: (bool, bool),
    from: Option<f64>,
}

impl<C: Commands> Widget<C> for Held<C> {
    type Element = Watch<C>;

    fn build(element: &Watch<C>, _cx: &mut BuildCx<'_>) -> Self {
        Held { watch: element.clone(), by: (false, false), from: None }
    }

    fn update(&mut self, element: &Watch<C>, _cx: &mut UpdateCx<'_>) {
        if self.watch != *element {
            self.watch = element.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
    }

    fn overhears(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let before = self.by;
        match event {
            Event::Focus(within) => self.by.1 = *within,
            Event::Pointer(pointer) => {
                let x = pointer.position().x;
                match pointer.phase() {
                    PointerPhase::Enter | PointerPhase::Move => self.by.0 = true,
                    PointerPhase::Leave | PointerPhase::Cancel => {
                        (self.by.0, self.from) = (false, None);
                    }
                    PointerPhase::Down => self.from = Some(x),
                    PointerPhase::Up => {
                        if self.from.take().is_some_and(|from| (x - from).abs() > SWIPE) {
                            cx.send(self.watch.swiped.clone());
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        let is = |(over, within)| over || within;
        if is(before) != is(self.by) {
            let watch = &self.watch;
            cx.send(if is(self.by) { watch.held.clone() } else { watch.left.clone() });
        }
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
