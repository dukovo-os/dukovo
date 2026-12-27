// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget that shows a dialog: `.dialog(Option<Dialog>)` wraps the
//! element in one, and while the dialog is `Some` it answers a
//! [`SurfaceKind::Dialog`] surface (section 20.3 of the design). The window
//! server keeps the dialog over its window and the host gives it the focus
//! (`host/surfaces.rs`); the dialog's Escape and its close button come
//! here as [`PopupEvent::Dismiss`], which sends the `on_cancel` command.
//! The dialog stays open until the app's view stops showing it, so a
//! dialog with no `on_cancel`, or one whose `on_cancel` keeps it open,
//! stays as it is.
//!
//! The question a `confirm` command asks is shown by the same widget, with
//! no element of its own under it, from the host (`host/dock.rs`).

use std::any::Any;
use std::rc::Rc;

use super::parts::Press;
use crate::access;
use crate::element::{Element, ElementKind, Kind, Node};
use crate::layout::{Layers, Size};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx,
    PopupEvent, Surface, SurfaceKind, UpdateCx,
};

/// What an open dialog shows, and what its dismissal does.
#[derive(Clone)]
pub(crate) struct Open {
    /// The dialog's content, framed.
    pub(crate) content: Rc<Node>,
    /// What Escape and the close button do; none when the app gave no
    /// `on_cancel`.
    pub(crate) dismissal: Option<Press>,
    /// What it is at, as [`Dialog::step`](super::Dialog::step) says.
    pub(crate) step: u64,
}

/// The element that shows a dialog while `open` is `Some`, over `inner`.
#[derive(Clone)]
struct HostKind {
    open: Option<Open>,
}

/// `inner` with `open` shown over it as a dialog.
pub(crate) fn hosting<C>(inner: Option<Element<C>>, open: Option<Open>) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(HostKind { open })), inner.into_iter().collect(), false)
}

/// The dialog the element `node` shows, while it shows one.
pub(crate) fn open_of(node: &Node) -> Option<&Open> {
    let Kind::Widget(kind) = &node.kind else { return None };
    let kind: &dyn Any = kind.as_ref();
    kind.downcast_ref::<HostKind>()?.open.as_ref()
}

/// Whether an element of `view` shows a dialog.
pub(crate) fn shows_dialog(view: &Node) -> bool {
    open_of(view).is_some() || view.children.iter().any(|child| shows_dialog(child))
}

/// The kind of an element that shows `open`.
pub(crate) fn showing(open: Open) -> Kind {
    Kind::Widget(Rc::new(HostKind { open: Some(open) }))
}

impl ElementKind for HostKind {
    fn name(&self) -> &'static str {
        "dialog_host"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Host { open: self.open.clone(), version: 0 })
    }
}

struct Host {
    open: Option<Open>,
    version: u64,
}

impl AnyWidget for Host {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<HostKind>() else { return };
        let same = match (&self.open, &kind.open) {
            (Some(was), Some(now)) => Rc::ptr_eq(&was.content, &now.content),
            (None, None) => true,
            _ => false,
        };
        self.open.clone_from(&kind.open);
        if !same {
            // A view that describes the content again has the window lay
            // the surface out again to match it; the dialog stays the one
            // that is open.
            self.version += 1;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if cx.len() == 0 {
            return room.fit(Size::new(0.0, 0.0));
        }
        Layers.layout(cx, room)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let open = self.open.as_ref()?;
        Some(Surface {
            content: Rc::clone(&open.content),
            version: self.version,
            kind: SurfaceKind::Dialog { modal: true, step: open.step },
        })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Popup(PopupEvent::Dismiss) = event else { return Handled::No };
        // With no `on_cancel`, Escape and the close button do nothing: the
        // dialog asks for one of its own buttons (section 20.3).
        let Some(press) = self.open.as_ref().and_then(|open| open.dismissal.as_ref()) else {
            return Handled::No;
        };
        press.fire(cx);
        cx.relayout();
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
