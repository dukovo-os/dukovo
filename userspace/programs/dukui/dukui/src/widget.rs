// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Widgets: the half of a control or a layout that DukUI keeps alive
//! between views (section 22.3 of the design).
//!
//! A view's element is a plain description; the first time it shows, its
//! kind builds a `Widget`, which then lives in the window tree's
//! `Retained` node and takes each later view's element in `update`. The
//! window tree lays widgets out (`LayoutCx`), paints them (`PaintCx`),
//! sends them events (`EventCx`) and asks them for their accessibility
//! nodes (`AccessCx`). The element's modifiers (padding, lengths,
//! transforms, clips, borders) are the window tree's, so a widget sees
//! only the room and the place its content has.
//!
//! The trait is the crate's own and is not public. The room a parent
//! gives ([`Constraints`]), the lengths an element asks for ([`Length`])
//! and the events are public, since layouts of an app's own and tests
//! name them.

mod constraints;
mod cx;
mod event;
#[cfg(test)]
pub(crate) mod probe;

use std::any::Any;
use std::ops::Range;

pub use constraints::{Constraints, Length};
pub(crate) use cx::{AccessCx, BuildCx, Dirty, EventCx, LayoutCx, PaintCx, UpdateCx};
pub use event::{
    Event, KeyCode, KeyEvent, KeyPhase, KeySet, PadControl, PadEvent, PenGesture, PointerButton,
    PointerButtons, PointerEvent, PointerId, PointerKind, PointerPhase, PointerSample, ScrollDelta,
    ScrollPhase, Tilt, Tool,
};
#[cfg(test)]
pub(crate) use event::{pointer, wheel};

use crate::access;
use crate::element::ElementKind;
use crate::layout::{Rect, Size};
use crate::render::Painter;
pub(crate) use crate::window_tree::focus::Focus;

/// Whether a widget handled an event. One that did not passes it to its
/// parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handled {
    /// It did; nothing else gets the event.
    Yes,
    /// It did not.
    No,
}

/// A motion a widget runs over and over: a property of the part of the
/// widget that moves, from `from` to `to` in `period`, then again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Loop {
    /// The part that moves, in the window.
    pub(crate) part: Rect,
    /// What moves: its offset across, or its turn.
    pub(crate) property: dukui_render::layer::Property,
    /// The value at the start of a round.
    pub(crate) from: f64,
    /// The value at its end.
    pub(crate) to: f64,
    /// How long a round takes.
    pub(crate) period: std::time::Duration,
}

/// The widget half of a control or a layout.
pub(crate) trait Widget: Any {
    /// Takes a later view's element, and says through `cx` what must be
    /// laid out, painted or described again.
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>);

    /// Chooses its size within `room`, and places its children through
    /// `cx`. A size larger than the room is the smallest the widget can
    /// take; the window tree cuts it to the room and clips the widget.
    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size;

    /// Where its first line of text sits, from its top, for
    /// `Align::Baseline`.
    fn baseline(&self) -> Option<f64> {
        None
    }

    /// Draws itself in `cx.bounds()`, and its children with
    /// `cx.paint_children`.
    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>);

    /// How it takes the keyboard's focus (section 16.1): a control that
    /// can act now is a stop, and one that cannot is skipped.
    fn focus(&self) -> Focus {
        Focus::None
    }

    /// Handles `event`, sending commands through `cx`.
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled;

    /// The motions it runs over and over on the render thread, without
    /// the UI thread's help: a busy bar's sweep, a ring's turn. Each is
    /// drawn at its start in `paint`. The window tree gathers them, and
    /// nothing moves them yet: each needs a layer of its own, which the
    /// window's one scene does not make (docs/deferred.md). Motions of
    /// this kind show that work is going on, so they are meant to run when
    /// the person reduces motion too.
    fn loops(&self, _bounds: Rect) -> Vec<Loop> {
        Vec::new()
    }

    /// For a widget that is one stop of the keyboard with a part of its
    /// own the keyboard is on, as a list's row: the children, from the
    /// widget's own down, that part is, which the screen reader's focus
    /// goes to. A grid's part is a cell of a row.
    fn focused_path(&self) -> Vec<usize> {
        Vec::new()
    }

    /// For a widget whose children the reader reads in groups, as a list's
    /// rows are by section: the children of each group, by index, which
    /// are next to each other. The first child of a group is its header,
    /// and its text names the group; a run of children with no header
    /// before it is not in a group.
    fn access_groups(&self) -> Vec<Range<usize>> {
        Vec::new()
    }

    /// For a widget that scrolls: scrolls so `area`, in the widget's own
    /// place, shows, moving as little as it takes, as the focus and the
    /// screen reader ask. Returns whether it moved.
    fn reveal(&mut self, _area: Rect) -> bool {
        false
    }

    /// Writes its node of the accessibility tree. A node left without a
    /// role is not read by itself: the reader reads its children.
    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node);
}
