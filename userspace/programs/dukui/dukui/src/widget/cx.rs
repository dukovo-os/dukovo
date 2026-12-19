// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each of a widget's methods may do (section 22.3's table of
//! contexts): build and update say what changed, layout measures and
//! places the children, paint draws them, an event sends commands, and
//! accessibility reads the widget's bounds.

use std::any::Any;

use dukui_platform::CursorShape;
use dukui_render::color::Color;
use dukui_text::Shaper;
use dukui_tokens::Token;

use crate::element::Act;
use crate::layout::{Align, Gap, Point, Rect, Size, Space};
use crate::modifiers::Modifiers;
use crate::reconcile::Retained;
use crate::render::Painter;
use crate::style::ControlSize;
use crate::widget::Constraints;
use crate::window_tree::env::{Direction, Env, Inherited};
use crate::window_tree::paint::{self as painting, PaintWalk};
use crate::window_tree::pass::{self, Measure, Pass};

/// What must be done again for a node, or for a node below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dirty {
    pub(crate) layout: bool,
    pub(crate) paint: bool,
    pub(crate) access: bool,
}

impl Dirty {
    /// Everything: a widget built for the first time.
    pub(crate) const ALL: Dirty = Dirty { layout: true, paint: true, access: true };

    pub(crate) fn merge(&mut self, other: Dirty) {
        self.layout |= other.layout;
        self.paint |= other.paint;
        self.access |= other.access;
    }
}

/// What building a widget reads.
pub(crate) struct BuildCx<'a> {
    pub(crate) env: &'a Env,
}

/// What a widget taking a later view's element says changed.
pub(crate) struct UpdateCx<'a> {
    pub(crate) dirty: &'a mut Dirty,
    /// What the window's widgets read, for a control that reads its
    /// command's label and state as its element changes.
    pub(crate) env: &'a Env,
}

impl UpdateCx<'_> {
    /// Its size or its children's places may change: lay it out again,
    /// and paint and describe it again.
    pub(crate) fn relayout(&mut self) {
        *self.dirty = Dirty::ALL;
    }

    /// Its node of the accessibility tree changed.
    pub(crate) fn accessibility_changed(&mut self) {
        self.dirty.access = true;
    }

    /// It looks different, and is the same size.
    pub(crate) fn repaint(&mut self) {
        self.dirty.paint = true;
    }
}

/// What laying out a widget's content reads and does: its children's
/// sizes under constraints, and their places.
pub(crate) struct LayoutCx<'a> {
    pub(crate) pass: &'a Pass<'a>,
    pub(crate) children: &'a mut [Retained],
    /// What the widget's content inherits.
    pub(crate) inherited: Inherited<'a>,
    pub(crate) modifiers: &'a Modifiers,
    /// Whether the children's places mirror, in a right-to-left region.
    pub(crate) mirrors: bool,
}

impl LayoutCx<'_> {
    pub(crate) fn len(&self) -> usize {
        self.children.len()
    }

    /// Child `index`'s size under `room`, which it meets. Asking again with
    /// the same constraints in one pass costs nothing.
    pub(crate) fn measure(&mut self, index: usize, room: Constraints) -> Size {
        self.measure_full(index, room).size
    }

    /// Child `index`'s size under `room`, with the size it wanted, which is
    /// larger when it cannot fit: what the stacks' overflow order reads.
    pub(crate) fn measure_full(&mut self, index: usize, room: Constraints) -> Measure {
        pass::measure(self.pass, &mut self.children[index], room, self.inherited)
    }

    /// Places child `index` at `origin`, from the widget's start corner, at
    /// `size`: a size it was measured at, or a smaller one, which clips it.
    /// A child not placed in a pass is not shown.
    pub(crate) fn place(&mut self, index: usize, origin: Point, size: Size) {
        pass::place(self.pass, &mut self.children[index], origin, size, self.inherited);
    }

    /// The modifiers of child `index`: its lengths and its alignment.
    pub(crate) fn child(&self, index: usize) -> &Modifiers {
        &self.children[index].modifiers
    }

    /// Where child `index`'s first line of text sits, from its top, as it
    /// was last laid out.
    pub(crate) fn child_baseline(&self, index: usize) -> Option<f64> {
        pass::baseline(&self.children[index])
    }

    /// The value `.layout_data(..)` gave child `index`.
    pub(crate) fn data(&self, index: usize) -> Option<&dyn Any> {
        let data = self.children[index].modifiers.layout_data.as_ref()?;
        Some(&*data.0)
    }

    /// The size of `space` in the tokens of this region.
    pub(crate) fn space(&self, space: Space) -> f64 {
        space.px(self.inherited.tokens)
    }

    /// The widget's own `.spacing(..)`, or `default`.
    pub(crate) fn spacing(&self, default: Space) -> f64 {
        self.modifiers.spacing.unwrap_or(Gap::Space(default)).px(self.inherited.tokens)
    }

    /// The widget's own `.line_spacing(..)`, or `default`.
    pub(crate) fn line_spacing(&self, default: Space) -> f64 {
        self.modifiers.line_spacing.unwrap_or(Gap::Space(default)).px(self.inherited.tokens)
    }

    /// The widget's own `.align(..)`, or `default`.
    pub(crate) fn align(&self, default: Align) -> Align {
        self.modifiers.align.unwrap_or(default)
    }

    /// Device pixels a logical pixel.
    pub(crate) fn scale(&self) -> f64 {
        self.pass.env.device_scale()
    }

    pub(crate) fn env(&self) -> &Env {
        self.pass.env
    }

    pub(crate) fn shaper(&self) -> &Shaper {
        &self.pass.env.shaper
    }

    /// The size of the controls in this region.
    pub(crate) fn control_size(&self) -> ControlSize {
        self.inherited.control_size
    }

    /// Keeps the children where the widget places them in a right-to-left
    /// region too, as a layout whose `mirrors` is false asks.
    pub(crate) fn keep_places(&mut self) {
        self.mirrors = false;
    }
}

/// What painting a widget reads, and its children's painting.
pub(crate) struct PaintCx<'a> {
    pub(crate) walk: &'a PaintWalk<'a>,
    pub(crate) children: &'a [Retained],
    /// Where the widget draws, in the window, on device pixels.
    pub(crate) bounds: Rect,
    pub(crate) inherited: Inherited<'a>,
}

impl PaintCx<'_> {
    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    /// The color of `token` in this region's scheme.
    pub(crate) fn color(&self, token: Token) -> Color {
        painting::color(self.inherited.tokens.color(token))
    }

    /// The color of the color token `name` in this region's scheme.
    pub(crate) fn color_named(&self, name: &str) -> Color {
        painting::color_named(self.inherited.tokens, name)
    }

    /// Which way this region reads.
    pub(crate) fn direction(&self) -> Direction {
        self.inherited.direction
    }

    pub(crate) fn len(&self) -> usize {
        self.children.len()
    }

    /// Where child `index` is in the window, if the last layout placed it.
    pub(crate) fn child_place(&self, index: usize) -> Option<Rect> {
        let child = &self.children[index];
        child.laid.placed.then_some(child.place)
    }

    /// Paints every child placed in the last layout, in order, so later
    /// children are drawn over earlier ones.
    pub(crate) fn paint_children(&self, painter: &mut Painter<'_>) {
        for index in 0..self.children.len() {
            self.paint_child(index, painter);
        }
    }

    /// Paints child `index`, with what its modifiers draw around it.
    pub(crate) fn paint_child(&self, index: usize, painter: &mut Painter<'_>) {
        let child = &self.children[index];
        if child.laid.placed {
            painting::paint_node(self.walk, child, painter, self.inherited);
        }
    }
}

/// What a widget handling an event may do.
pub(crate) struct EventCx<'a> {
    /// The widget's size, from the top-left corner its event's positions
    /// are measured from.
    pub(crate) size: Size,
    pub(crate) direction: Direction,
    pub(crate) sent: &'a mut Vec<Act>,
    pub(crate) dirty: &'a mut Dirty,
    pub(crate) cursor: &'a mut Option<CursorShape>,
}

impl EventCx<'_> {
    /// Has the pointer show as `shape` while it is over the widget: the
    /// deepest widget under the pointer that names a shape has its way,
    /// and the arrow shows where none does.
    pub(crate) fn set_cursor(&mut self, shape: CursorShape) {
        self.cursor.get_or_insert(shape);
    }

    /// Sends `act`'s command where its route says, after the event.
    pub(crate) fn send(&mut self, act: Act) {
        self.sent.push(act);
    }

    /// Sends `act`'s command as [`EventCx::send`] does, as the person's
    /// edit of the value the widget shows, whose undo steps merge while
    /// the person keeps editing.
    pub(crate) fn send_edit(&mut self, act: Act) {
        self.sent.push(Act { edit: true, ..act });
    }

    /// The widget's size, from the top-left corner its event's positions
    /// are measured from.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// Which way the widget's region reads.
    pub(crate) fn direction(&self) -> Direction {
        self.direction
    }

    /// Its size or its children's places changed.
    pub(crate) fn relayout(&mut self) {
        *self.dirty = Dirty::ALL;
    }

    /// It looks different.
    pub(crate) fn repaint(&mut self) {
        self.dirty.paint = true;
    }
}

/// What a widget writing its accessibility node reads.
pub(crate) struct AccessCx {
    /// Where the widget draws, in the window, before any transform.
    pub(crate) bounds: Rect,
}

impl AccessCx {
    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }
}
