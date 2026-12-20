// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each of a widget's methods may do (section 22.3's table of
//! contexts): build and update say what changed, layout measures and
//! places the children, paint draws them, an event sends commands, and
//! accessibility reads the widget's bounds.

use std::any::Any;
use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::CursorShape;
use dukui_render::color::Color;
use dukui_text::Shaper;
use dukui_tokens::Token;

use crate::Text;
use crate::clipboard::ClipboardData;
use crate::element::{Act, RunMark};
use crate::layout::{Align, Gap, Point, Rect, Size, Space};
use crate::modifiers::Modifiers;
use crate::reconcile::Retained;
use crate::render::Painter;
use crate::render::ScrollLayer;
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
    /// What the update asks of the window beyond a new look.
    pub(crate) effects: &'a mut Vec<Effect>,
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

    /// Has the screen reader say `text`, politely: what a new view shows
    /// that a person who cannot see it would miss, such as the error a
    /// field gains.
    pub(crate) fn announce(&mut self, text: impl Into<Text>) {
        self.effects.push(Effect::Announce(text.into()));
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

    /// Where child `index` placed its own children in this layout: the
    /// top of each, from its top, in order.
    pub(crate) fn child_rows(&self, index: usize) -> Vec<f64> {
        let child = &self.children[index];
        child
            .children
            .iter()
            .filter(|row| row.laid.placed)
            .map(|row| row.laid.relative.top())
            .collect()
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
    /// Whether the focus ring is drawn around the widget.
    pub(crate) ringed: bool,
    /// The number of the widget's node, which it keeps while it lives.
    pub(crate) serial: u64,
}

impl PaintCx<'_> {
    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    /// The device pixels a logical pixel.
    pub(crate) fn scale(&self) -> f64 {
        self.walk.env.device_scale()
    }

    /// The number of the widget's node, which keys the layers it draws.
    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }

    /// Where the widget puts the layers it draws its scrolling content
    /// into, when the window draws scrolling content so.
    pub(crate) fn layers(&self) -> Option<&RefCell<Vec<ScrollLayer>>> {
        self.walk.layers
    }

    /// Whether the focus ring is drawn around the widget: it has the
    /// keyboard's focus, and the person uses the keyboard.
    pub(crate) fn ringed(&self) -> bool {
        self.ringed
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

    /// Paints every child as [`PaintCx::paint_children`] does, into the
    /// scene of a scroll layer `painter` records. A scroll or a list among
    /// the children draws into that scene too: a layer of its own would sit
    /// in the window at the place it has before the layer's scroll moves
    /// it.
    pub(crate) fn paint_children_in_layer(&self, painter: &mut Painter<'_>) {
        let walk = PaintWalk { layers: None, ..*self.walk };
        for child in self.children.iter().filter(|child| child.laid.placed) {
            painting::paint_node(&walk, child, painter, self.inherited);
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

/// What a widget's event asks of the window beyond its commands, which
/// the window's host carries out after the event: a text control's
/// clipboard, its primary selection and what it has the reader say, and
/// the end of a list row's renaming.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    /// Put this on the clipboard, as the person's copy or cut.
    Copy(ClipboardData),
    /// Read the clipboard's text, which comes back to the widget as
    /// [`Event::Pasted`](crate::widget::Event::Pasted).
    Paste,
    /// Offer this as the primary selection, which a middle click pastes
    /// in another program; none takes the offer back.
    PrimarySelection(Option<String>),
    /// Have the screen reader say this, politely.
    Announce(Text),
    /// The field of a list row being renamed ended: with the text the
    /// person gave, which the list sends to the app, or with none when
    /// they kept the name or dropped the draft (`.edit_row`).
    Renamed(Option<String>),
}

/// What a widget handling an event may do.
pub(crate) struct EventCx<'a> {
    /// The widget's size, from the top-left corner its event's positions
    /// are measured from.
    pub(crate) size: Size,
    pub(crate) direction: Direction,
    pub(crate) sent: &'a mut Vec<Act>,
    pub(crate) effects: &'a mut Vec<Effect>,
    pub(crate) dirty: &'a mut Dirty,
    pub(crate) cursor: &'a mut Option<CursorShape>,
    /// The app's clock, from the time the app started.
    pub(crate) now: Duration,
    /// Whether the person reduces motion.
    pub(crate) reduce_motion: bool,
    /// The path, from this widget's children down, of the widget the
    /// event was meant for, when the event comes up to this widget from
    /// inside it.
    pub(crate) below: &'a [usize],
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

    /// Sends `act`'s command as [`EventCx::send`] does, as the person's
    /// edit of the text the widget shows, which `mark` says the editing
    /// core made: the edits of one run of typing, deleting or composing
    /// in the widget make one undo step, named by the kind of the edit
    /// that began it (section 9.10).
    pub(crate) fn send_text_edit(&mut self, act: Act, mark: RunMark) {
        self.sent.push(Act { edit: true, run: Some(mark), ..act });
    }

    /// Puts `data` on the clipboard, as the person's copy or cut. It is
    /// carried out only when the person's own input a moment before led
    /// to it, as windowd asks of every copy.
    pub(crate) fn copy(&mut self, data: ClipboardData) {
        self.effects.push(Effect::Copy(data));
    }

    /// Asks for the clipboard's text, which comes back to this widget as
    /// [`Event::Pasted`](crate::widget::Event::Pasted) once it is read:
    /// the program that holds the clipboard may be slow, so it is read
    /// off the UI thread. It is read only when the person's own input a
    /// moment before led to it, and nothing comes back when it is not or
    /// when the clipboard holds no text.
    pub(crate) fn paste(&mut self) {
        self.effects.push(Effect::Paste);
    }

    /// Offers `text`, the person's selection, as the primary selection,
    /// which a middle click pastes, or takes the offer back with `None`.
    /// A field that holds a secret never offers its text.
    pub(crate) fn set_primary_selection(&mut self, text: Option<String>) {
        self.effects.push(Effect::PrimarySelection(text));
    }

    /// Has the screen reader say `text`, politely: what an edit did that
    /// does not show where the person's reader is, such as "Copied".
    pub(crate) fn announce(&mut self, text: impl Into<Text>) {
        self.effects.push(Effect::Announce(text.into()));
    }

    /// The app's clock when the event came, from the time the app
    /// started: what the editing core times a pause in typing by.
    pub(crate) fn now(&self) -> Duration {
        self.now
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

    /// The child the event comes up through: the one that holds the
    /// widget the event was meant for, as a screen reader's action on a
    /// list's row reaches the list. None when it was meant for this widget.
    pub(crate) fn via_child(&self) -> Option<usize> {
        self.below.first().copied()
    }

    /// The path, from this widget's children down, of the widget the event
    /// was meant for, as the text a press on a list's row landed on: empty
    /// when it was meant for this widget.
    pub(crate) fn via(&self) -> &[usize] {
        self.below
    }

    /// Ends the renaming of the list row whose field this is, with the
    /// text to rename it to, or none to keep its name.
    pub(crate) fn renamed(&mut self, text: Option<String>) {
        self.effects.push(Effect::Renamed(text));
    }

    /// Whether the person reduces motion: a scroll stops at its ends
    /// rather than stretching (section 19).
    pub(crate) fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// Its size or its children's places changed.
    pub(crate) fn relayout(&mut self) {
        *self.dirty = Dirty::ALL;
    }

    /// It looks different.
    pub(crate) fn repaint(&mut self) {
        self.dirty.paint = true;
    }

    /// Its node of the accessibility tree changed.
    pub(crate) fn accessibility_changed(&mut self) {
        self.dirty.access = true;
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
