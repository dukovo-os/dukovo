// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Deferred views: elements whose content a component's method makes once
//! the room they are laid out in is known (sections 11.7 and 11.9 of the
//! design).
//!
//! A view holds a [`DeferredKind`] node with no children. The window host
//! fills it (`host/deferred.rs`) by calling its [`DeferredSource`] with the
//! component whose view holds it and an [`Ask`]: the room the node had at
//! the last layout, or the window's size on its first view, with that
//! room's [`SizeClass`] and the person's [`Idiom`]. The node's widget lays
//! its one child out in all its room and remembers that room; after each
//! layout the host asks the source whether the room it has now needs
//! another build, and builds and lays out again before the frame is drawn.
//!
//! In a deferred node's subtree, `reconcile` matches siblings by `.id`
//! and hands a node left unmatched among its siblings to a new node with
//! the same `.id` or key elsewhere in the subtree, so a search field
//! keeps its text when a layout of one pane becomes one of two. When a
//! layout shows the wrong content for its room, compare the [`Ask`] its
//! `DeferredKind` was built for with the room `DeferredWidget` remembers;
//! a source that cannot settle on a room is named, with the class it was
//! built for, by the host's bug line.

use std::any::Any;
use std::rc::Rc;

use crate::access;
use crate::element::{ElementKind, Kind, Node};
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The widths DukUI names, in logical pixels (section 11.7): a room's
/// class follows the person's text size, since a window at 200 percent
/// text has half the logical width it has at 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SizeClass {
    /// Under 600 logical pixels: one pane at a time.
    Compact,
    /// 600 to 1199: two panes side by side.
    Regular,
    /// 1200 and over: three panes, or two and an inspector.
    Expanded,
}

impl SizeClass {
    /// The narrowest a regular room is, in logical pixels.
    pub const REGULAR_FROM: f64 = 600.0;
    /// The narrowest an expanded room is, in logical pixels.
    pub const EXPANDED_FROM: f64 = 1200.0;

    /// The class of a room `width` logical pixels wide.
    #[must_use]
    pub fn of(width: f64) -> SizeClass {
        if width >= SizeClass::EXPANDED_FROM {
            SizeClass::Expanded
        } else if width >= SizeClass::REGULAR_FROM {
            SizeClass::Regular
        } else {
            SizeClass::Compact
        }
    }
}

/// How the person uses the machine (section 11.7), apart from how much
/// room a window has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Idiom {
    /// A keyboard and a pointer at arm's length.
    #[default]
    Desk,
    /// A television across the room, driven by a controller.
    Couch,
}

/// What a deferred node's content is built for, which the filled view
/// keeps so the next layout can ask whether its room needs another build.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ask {
    /// The room the node was last laid out in; none on its first view,
    /// whose class is the window's.
    pub(crate) room: Option<Size>,
    /// The window's size in logical pixels, which a first view takes for
    /// its room.
    pub(crate) window: Size,
    /// The class of the room, or of the window on a first view.
    pub(crate) class: SizeClass,
    /// The device pixels a logical pixel is, which builds the node again
    /// when it changes.
    pub(crate) scale: f64,
    /// The idiom of the window, which builds the node again when it
    /// changes.
    pub(crate) idiom: Idiom,
    /// The serial of the deferred node, which a source keeps what it
    /// remembers of one node by, as a page stack its Forward history;
    /// none before the node first shows.
    pub(crate) serial: Option<u64>,
}

/// A component's method that builds a deferred node's content, with the
/// component's type hidden, as a menu's or a list's method is.
pub(crate) trait DeferredSource {
    /// The name of the component type the method belongs to, for the log.
    fn owner_type(&self) -> &'static str;

    /// The child for `ask`, built by `owner` (a `&T` behind `Any`); none
    /// when `owner` is another type.
    fn build(&self, owner: &dyn Any, ask: &Ask) -> Option<Rc<Node>>;

    /// Whether a layout's room `now` needs another build than `used`.
    fn rebuild(&self, used: &Ask, now: Size) -> bool;

    /// What the view gave the source to show, as a split's panes: part of
    /// the view that holds the node, though none is among its children, so
    /// the parts in it have views.
    fn held(&self) -> Vec<&Rc<Node>> {
        Vec::new()
    }

    /// The source with `held` in the place of what [`DeferredSource::held`]
    /// gives, in the same order. None for one that holds nothing.
    fn holding(&self, _held: Vec<Rc<Node>>) -> Option<Rc<dyn DeferredSource>> {
        None
    }
}

/// The node whose child its source builds.
#[derive(Clone)]
pub(crate) struct DeferredKind {
    pub(crate) source: Rc<dyn DeferredSource>,
    /// What its child was built for, once the host built it.
    pub(crate) built: Option<Ask>,
}

impl DeferredKind {
    pub(crate) fn new(source: Rc<dyn DeferredSource>) -> DeferredKind {
        DeferredKind { source, built: None }
    }
}

impl ElementKind for DeferredKind {
    fn name(&self) -> &'static str {
        "deferred"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(DeferredWidget::default())
    }
}

/// The widget of a deferred node: its child fills all its room, which it
/// remembers for the next build.
#[derive(Default)]
pub(crate) struct DeferredWidget {
    room: Option<Size>,
}

impl DeferredWidget {
    /// The room the last layout gave it, in logical pixels.
    pub(crate) fn room(&self) -> Option<Size> {
        self.room
    }
}

impl AnyWidget for DeferredWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let content = if cx.len() > 0 { cx.measure(0, room) } else { Size::default() };
        // An axis nothing bounds, as a scroll's length, takes the content's
        // size there.
        let all = |most: f64, content: f64| if most.is_finite() { most } else { content };
        let size = room.fit(Size::new(
            all(room.max.width, content.width),
            all(room.max.height, content.height),
        ));
        if cx.len() > 0 {
            cx.place(0, Point::new(0.0, 0.0), size);
        }
        self.room = Some(size);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// The kind of `node`, if it is a deferred node.
pub(crate) fn kind_of(node: &Node) -> Option<&DeferredKind> {
    match &node.kind {
        Kind::Widget(kind) => {
            let kind: &dyn Any = kind.as_ref();
            kind.downcast_ref()
        }
        Kind::Empty | Kind::Part(_) => None,
    }
}

/// Whether `node` is a deferred node, whose subtree `reconcile` matches
/// by `.id` and key across its layouts.
pub(crate) fn is_deferred(node: &Node) -> bool {
    kind_of(node).is_some()
}

crate::recording::kept::own_variants!(SizeClass { Compact, Regular, Expanded });
crate::recording::kept::own_variants!(Idiom { Desk, Couch });

#[cfg(test)]
mod tests;
