// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list a widget shows over its window while it is open: a combo box's
//! choices (section 12 of the design).
//!
//! It is an overlay of the palette's kind: the host stacks the list's layer
//! over the app's view, so the app's widgets and their paths stay where they
//! were, and the widget that shows the list keeps the keyboard's focus and
//! its state. The window asks the tree after each layout which widget has a
//! list open (`Widget::popup`), shows the stack again when the list, its
//! place or its widget changed, and sends the widget what the person does
//! in the list as `Event::Popup`: a press on a row, the wheel over it, and
//! a press anywhere else, which closes it, the widget's own included. The
//! layer places the list under the widget, or over it when the window has
//! more room there.
//!
//! When a list shows in the wrong place, compare the widget's place in
//! the window with the layer's anchor; when a press does nothing, compare
//! the path of the row it hit with `LIST`.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{Platform, PointerEvent, PointerKind};

use super::WindowHost;
use crate::element::{Element, ElementKind, Kind, Node};
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, PopupEvent,
    UpdateCx, Widget,
};
use crate::{access, window_tree::env::Direction};

/// The path of a layer's list among the stack's children: the layer is the
/// stack's second, and the list its first.
const LIST: [usize; 2] = [1, 0];

/// The room kept between the list and the window's edge, in logical
/// pixels.
const MARGIN: f64 = 4.0;

/// The list a widget shows, as the host last showed it.
pub(super) struct Open {
    owner: Vec<usize>,
    anchor: Rect,
    version: u64,
    layer: Rc<Node>,
}

impl Open {
    /// The layer to stack over the view.
    pub(super) fn layer(&self) -> Rc<Node> {
        Rc::clone(&self.layer)
    }
}

impl<P: Platform> WindowHost<P> {
    /// Learns which widget has a list open and where, and shows the stack
    /// again when that differs from what shows. Returns whether it did.
    pub(super) fn sync_popup(&mut self) -> bool {
        let shown = self.tree.popup();
        let unchanged = match (&shown, &self.popup) {
            (None, None) => true,
            (Some(now), Some(open)) => {
                now.owner == open.owner
                    && now.anchor == open.anchor
                    && now.popup.version == open.version
            }
            _ => false,
        };
        if unchanged {
            return false;
        }
        self.popup = shown.map(|shown| Open {
            layer: layer(shown.anchor, shown.popup.list),
            owner: shown.owner,
            anchor: shown.anchor,
            version: shown.popup.version,
        });
        self.reshow();
        true
    }

    /// Takes the pointer's `event` where it is for the open list: a press
    /// on a row picks it, one outside the list and its widget closes the
    /// list, and the wheel over the list scrolls it. Returns whether the
    /// event was taken.
    pub(super) fn popup_pointer(&mut self, event: &PointerEvent) -> bool {
        let Some(open) = &self.popup else { return false };
        let owner = open.owner.clone();
        let text_size = self.tree.env().text_size;
        let chain = self.tree.hit(Point::new(event.x / text_size, event.y / text_size));
        let in_list = chain.iter().any(|path| path.starts_with(&LIST));
        let row = chain
            .iter()
            .find(|path| path.len() == LIST.len() + 1 && path.starts_with(&LIST))
            .map(|path| path[LIST.len()]);
        let (told, taken) = match event.kind {
            PointerKind::Move => (row.map(PopupEvent::Hover), false),
            PointerKind::Scroll { y, .. } if in_list => (Some(PopupEvent::Scroll(rows(y))), true),
            PointerKind::Button { pressed: true, .. } if in_list => {
                (row.map(PopupEvent::Pick), true)
            }
            // The layer covers the window, so a press on the widget itself
            // lands here too, and closes the list it opened.
            PointerKind::Button { pressed: true, .. } => (Some(PopupEvent::Dismiss), true),
            _ => (None, false),
        };
        if let Some(told) = told {
            let dispatched = self.tree.deliver(&[owner], &Event::Popup(told));
            self.send(&dispatched.sent);
        }
        taken
    }
}

/// How many rows the wheel's `delta` moves a list: one for each notch, in
/// the direction it points.
fn rows(delta: f64) -> isize {
    if delta > 0.0 {
        1
    } else if delta < 0.0 {
        -1
    } else {
        0
    }
}

/// The layer that places `list` by `anchor`.
fn layer(anchor: Rect, list: Rc<Node>) -> Rc<Node> {
    let children = vec![Element::<()>::from_rc(list)];
    Element::<()>::new(Kind::Widget(Rc::new(Layer { anchor })), children, false).node
}

/// A layer: the whole window, with its one child, the list, placed beside
/// `anchor`.
#[derive(Clone, PartialEq)]
struct Layer {
    anchor: Rect,
}

impl ElementKind for Layer {
    fn name(&self) -> &'static str {
        "popup"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn Widget> {
        Box::new(LayerWidget { layer: self.clone() })
    }
}

struct LayerWidget {
    layer: Layer,
}

impl Widget for LayerWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(layer) = element.downcast_ref::<Layer>() else { return };
        if *layer != self.layer {
            self.layer = layer.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let window = room.fit(room.max);
        if cx.len() == 0 {
            return window;
        }
        // The anchor is in the window's own coordinates, so the list is
        // placed in them too, whichever way the window reads.
        cx.keep_places();
        let anchor = self.layer.anchor;
        let across = (window.width - 2.0 * MARGIN).max(0.0);
        let least = Size::new(anchor.width().min(across), 0.0);
        let wanted =
            cx.measure(0, Constraints { min: least, max: Size::new(across, window.height) });
        let below = (window.height - anchor.bottom() - MARGIN).max(0.0);
        let above = (anchor.top() - MARGIN).max(0.0);
        let (top, height) = if wanted.height <= below || below >= above {
            (anchor.bottom(), wanted.height.min(below))
        } else {
            let height = wanted.height.min(above);
            (anchor.top() - height, height)
        };
        let start = match cx.inherited.direction {
            Direction::LeftToRight => anchor.left(),
            Direction::RightToLeft => anchor.right() - wanted.width,
        };
        let left = start.clamp(MARGIN, (window.width - wanted.width - MARGIN).max(MARGIN));
        cx.place(0, Point::new(left, top), Size::new(wanted.width, height));
        window
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
