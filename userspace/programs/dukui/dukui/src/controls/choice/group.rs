// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The groups of items a choice or a set of choices shows: radio buttons
//! one under the other, check boxes, buttons side by side in one strip,
//! items the app draws, side by side in as many rows as they need, or lines
//! in a box (`listed`).
//!
//! A group holds an item for each choice, and each item holds the command
//! that picks it, so a press on an item sends that command and the group
//! itself sends nothing. A group reads as a radio group, or as a plain
//! group for check boxes and toggle buttons, and says to the window's
//! focus how it takes it: a radio group and a strip are one stop of Tab's
//! with the arrows within, a radio group's arrows choosing the item they
//! reach, and check boxes are a stop each.

use std::any::Any;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Line, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::super::lines::paint_ground;
use super::super::look::{
    Emphasis, Face, LookState, Shown, Touch, button_face, control_height, face_ink, from_start,
    same_act, two_stops,
};
use super::super::toggle::{BOX, GAP, paint_box};
use super::listed;
use crate::access::{self, Action, Role, State};
use crate::command::label_message;
use crate::element::{Act, ElementKind};
use crate::layout::Space;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// Room on each side of a label in a button of a strip.
const SEGMENT_PADDING: f64 = 12.0;

/// How wide the dot of a chosen radio button is.
const DOT: f64 = 7.0;

/// Room between two radio buttons that are side by side.
const RADIO_GAP: f64 = 16.0;

/// Room between two items the app draws.
const DRAWN_GAP: f64 = 9.0;

/// How far the ground under a drawn item reaches past it while the pointer
/// is over it.
const DRAWN_HOVER: f64 = 3.0;

/// How long after a press on a drawn item another one is the second of a
/// double press, in microseconds, as in a list.
const DOUBLE_PRESS: u64 = 500_000;

/// How the items of a group are placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// One under the other.
    Column,
    /// Side by side, joined into one strip.
    Strip,
    /// Side by side and apart, wrapped into rows: items with words, whose
    /// rows are as far apart as those of a column.
    Row,
    /// The same with one gap both ways: items the app draws.
    Flow,
    /// One under the other in a box, each as wide as the box.
    Lines,
}

/// What an item draws at its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    /// A round box with a dot when chosen.
    Radio,
    /// A square box with a tick when chosen.
    Check,
    /// None: the whole item is a button of a strip.
    Segment,
    /// None: the item's one child, which the app made, is all it shows.
    Drawn,
    /// None: the item is a line, which is on the selection when chosen.
    Line,
}

/// Where an item is in its group, which tells a strip's button which of
/// its sides join its neighbors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Only,
    First,
    Middle,
    Last,
}

impl Place {
    /// The place of the `index`th of `count` items.
    pub(super) fn of(index: usize, count: usize) -> Place {
        match (index, index + 1 == count) {
            (0, true) => Place::Only,
            (0, false) => Place::First,
            (_, true) => Place::Last,
            (_, false) => Place::Middle,
        }
    }

    /// Whether a neighbor joins the item at its start and at its end.
    fn joined(self) -> (bool, bool) {
        match self {
            Place::Only => (false, false),
            Place::First => (false, true),
            Place::Middle => (true, true),
            Place::Last => (true, false),
        }
    }
}

/// A group of items, as its element says.
#[derive(Clone)]
pub(super) struct GroupKind {
    /// The command made for the value that shows: it names the group, and
    /// the window says whether it can run.
    shown: Act,
    shape: Shape,
    role: Role,
    focus: Focus,
    /// The children that are on: a strip draws them over the others, so
    /// their borders show whole.
    raised: Vec<usize>,
}

impl GroupKind {
    /// The group of a single choice's items.
    pub(super) fn of_choice(shown: Act, shape: Shape, raised: Vec<usize>) -> GroupKind {
        let focus = match shape {
            Shape::Column | Shape::Row | Shape::Flow | Shape::Lines => Focus::Chooser,
            Shape::Strip => Focus::Group,
        };
        GroupKind { shown, shape, role: Role::RadioGroup, focus, raised }
    }

    /// The group of the items of a set.
    pub(super) fn of_set(shown: Act, shape: Shape, raised: Vec<usize>) -> GroupKind {
        let focus = match shape {
            Shape::Column | Shape::Row | Shape::Flow | Shape::Lines => Focus::None,
            Shape::Strip => Focus::Group,
        };
        GroupKind { shown, shape, role: Role::Group, focus, raised }
    }
}

impl ElementKind for GroupKind {
    fn name(&self) -> &'static str {
        "choice"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(GroupWidget::new(self.clone(), cx.env))
    }
}

struct GroupWidget {
    kind: GroupKind,
    name: Text,
    shown: Shown,
}

impl GroupWidget {
    fn new(kind: GroupKind, env: &Env) -> GroupWidget {
        let mut widget = GroupWidget {
            kind,
            name: Text::verbatim(""),
            shown: Shown { available: true, reason: None },
        };
        widget.read(env);
        widget
    }

    /// The group is named by the command's `.title`, which reads without
    /// the value beside it, or else by its label.
    fn read(&mut self, env: &Env) {
        let command = &*self.kind.shown.command;
        self.name = env
            .command_attribute(command, "title")
            .map_or_else(|| label_message(command), Text::from);
        self.shown = Shown::of(env, &self.kind.shown);
    }

    fn lay_out_column(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let gap = cx.spacing(Space::Label);
        let mut down = 0.0_f64;
        let mut widest = 0.0_f64;
        for index in 0..cx.len() {
            let size =
                cx.measure(index, Constraints::loose(Size::new(room.max.width, f64::INFINITY)));
            cx.place(index, Point::new(0.0, down), size);
            down += size.height + gap;
            widest = widest.max(size.width);
        }
        let height = if cx.len() == 0 { 0.0 } else { down - gap };
        room.fit(Size::new(widest, height))
    }

    /// Rows of items `beside` apart, which are `below` apart themselves. The
    /// items of a row that `stretches` are all as high as its highest.
    fn lay_out_flow(
        cx: &mut LayoutCx<'_>,
        room: Constraints,
        (beside, below): (f64, f64),
        stretches: bool,
    ) -> Size {
        let (mut across, mut down) = (0.0_f64, 0.0_f64);
        let (mut widest, mut high) = (0.0_f64, 0.0_f64);
        let mut row: Vec<(usize, f64, Size)> = Vec::new();
        let place = |cx: &mut LayoutCx<'_>, row: &mut Vec<(usize, f64, Size)>, down, high| {
            for (index, across, mut size) in row.drain(..) {
                if stretches && size.height < high {
                    size = cx.measure(index, Constraints::tight(Size::new(size.width, high)));
                }
                cx.place(index, Point::new(across, down), size);
            }
        };
        for index in 0..cx.len() {
            let size =
                cx.measure(index, Constraints::loose(Size::new(room.max.width, f64::INFINITY)));
            if across > 0.0 && across + size.width > room.max.width {
                place(cx, &mut row, down, high);
                down += high + below;
                (across, high) = (0.0, 0.0);
            }
            row.push((index, across, size));
            widest = widest.max(across + size.width);
            high = high.max(size.height);
            across += size.width + beside;
        }
        place(cx, &mut row, down, high);
        room.fit(Size::new(widest, down + high))
    }

    fn lay_out_strip(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let at_most =
            |width| Constraints { min: Size::new(0.0, height), max: Size::new(width, height) };
        let mut sizes: Vec<Size> =
            (0..cx.len()).map(|index| cx.measure(index, at_most(f64::INFINITY))).collect();
        // Neighbors share the line between them.
        let shared = cx.len().saturating_sub(1) as f64;
        let wanted: f64 = sizes.iter().map(|size| size.width).sum();
        if wanted - shared > room.max.width {
            // Each gives up the same part of its width, and cuts its words.
            let part = (room.max.width + shared).max(0.0) / wanted;
            for (index, size) in sizes.iter_mut().enumerate() {
                *size = cx.measure(index, at_most(size.width * part));
            }
        }
        let mut across = 0.0_f64;
        for (index, size) in sizes.into_iter().enumerate() {
            cx.place(index, Point::new(across, 0.0), size);
            across += size.width - 1.0;
        }
        room.fit(Size::new(if cx.len() == 0 { 0.0 } else { across + 1.0 }, height))
    }
}

impl AnyWidget for GroupWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<GroupKind>() else { return };
        let (name, available, reason) =
            (self.name.clone(), self.shown.available, self.shown.reason.clone());
        let reshaped = kind.shape != self.kind.shape;
        let raised = kind.raised != self.kind.raised;
        self.kind = kind.clone();
        self.read(cx.env);
        if reshaped {
            cx.relayout();
        } else if raised {
            cx.repaint();
        }
        if name != self.name || available != self.shown.available || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        match self.kind.shape {
            Shape::Column => Self::lay_out_column(cx, room),
            Shape::Strip => Self::lay_out_strip(cx, room),
            Shape::Lines => listed::lay_out_box(cx, room),
            Shape::Row => {
                let below = cx.spacing(Space::Label);
                Self::lay_out_flow(cx, room, (RADIO_GAP, below), false)
            }
            Shape::Flow => {
                let said = cx.said_spacing();
                let beside = said.unwrap_or(DRAWN_GAP);
                Self::lay_out_flow(cx, room, (beside, beside), true)
            }
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.kind.shape == Shape::Lines {
            paint_ground(cx, painter, cx.bounds());
        }
        let raised = &self.kind.raised;
        (0..cx.len()).filter(|index| !raised.contains(index)).for_each(|index| {
            cx.paint_child(index, painter);
        });
        raised.iter().for_each(|&index| cx.paint_child(index, painter));
    }

    fn focus(&self) -> Focus {
        if self.shown.available { self.kind.focus } else { Focus::None }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(self.kind.role);
        node.set_name(self.name.clone());
        if let Some(reason) = &self.shown.reason
            && !self.shown.available
        {
            node.set_disabled(reason.clone());
        }
    }
}

/// An item: one choice of a group.
#[derive(Clone)]
pub(super) struct ItemKind {
    pub(super) mark: Mark,
    /// How the screen reader reads it.
    pub(super) role: Role,
    pub(super) label: Text,
    /// The command that picks the item, or flips it in a set.
    pub(super) act: Act,
    /// The command of the whole group, whose state the item shares.
    pub(super) gate: Act,
    pub(super) on: bool,
    pub(super) place: Place,
    /// What a drawn item, or a line of a box, shows beyond its name.
    pub(super) description: Option<Text>,
    /// What a drawn item sends when it is pressed twice, or with Enter.
    pub(super) activation: Option<Act>,
}

impl ElementKind for ItemKind {
    fn name(&self) -> &'static str {
        "choice item"
    }

    /// One of several in a set is no value of its own: it is flipped.
    fn values(&self) -> Vec<(Act, Text)> {
        if matches!(self.role, Role::CheckBox | Role::ToggleButton) {
            return Vec::new();
        }
        vec![(self.act.clone(), self.label.clone())]
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ItemWidget::new(self.clone(), cx.env))
    }
}

struct ItemWidget {
    kind: ItemKind,
    words: String,
    shown: Shown,
    touch: Touch,
    /// When it was last pressed, in microseconds: a press soon after it is
    /// the second of a double one.
    last_press: Option<u64>,
    text: Option<Arc<Laid>>,
    /// Where the label's left edge sits from the start edge, for a box
    /// and its label.
    label_at: f64,
}

impl ItemWidget {
    fn new(kind: ItemKind, env: &Env) -> ItemWidget {
        let mut widget = ItemWidget {
            kind,
            words: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            last_press: None,
            text: None,
            label_at: 0.0,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        self.words = env.text(&self.kind.label);
        self.shown = Shown::of(env, &self.kind.gate);
    }

    /// Whether a press picks it: an item that is chosen already has
    /// nothing to change.
    fn changes_on_press(&self) -> bool {
        self.shown.available && !(self.kind.role == Role::RadioButton && self.kind.on)
    }

    /// Whether `event`, which presses the item, is one that `.on_activate`
    /// is for: the second press of two, Enter, or the reader's on the item
    /// that is chosen.
    fn is_activated_by(&mut self, event: &Event) -> bool {
        match event {
            Event::Pointer(pointer) => {
                let at = pointer.time();
                let is_second =
                    self.last_press.is_some_and(|last| at.saturating_sub(last) <= DOUBLE_PRESS);
                self.last_press = (!is_second).then_some(at);
                is_second && self.shown.available
            }
            Event::Key(key) => {
                matches!(key.key(), Key::Named(Named::Enter)) && self.shown.available
            }
            _ => self.kind.on && self.shown.available,
        }
    }

    fn lay_out_segment(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let least = cx.token_size("control-size.button-width");
        let available =
            room.max.width.is_finite().then(|| (room.max.width - 2.0 * SEGMENT_PADDING).max(0.0));
        let laid = cx.line(&self.words, &TextStyle::body(), available);
        let width = (laid.size().width + 2.0 * SEGMENT_PADDING).max(least);
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn lay_out_box(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let row = cx.token_size("control-size.row");
        let available = room.max.width.is_finite().then(|| (room.max.width - BOX - GAP).max(0.0));
        let laid = cx.line(&self.words, &TextStyle::body(), available);
        let width = laid.size().width + GAP + BOX;
        let height = laid.size().height.max(BOX).max(row);
        self.label_at = BOX + GAP;
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint_segment(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let face = match (self.kind.on, self.touch.face()) {
            (true, _) => Face::Chosen,
            (false, face) => face,
        };
        let (at_start, at_end) = self.kind.place.joined();
        let (left, right) = match cx.direction() {
            Direction::LeftToRight => (at_start, at_end),
            Direction::RightToLeft => (at_end, at_start),
        };
        joined_face(cx, painter, bounds, face, left, right);
        let Some(laid) = &self.text else { return };
        let size = laid.size();
        let x = bounds.left() + (bounds.width() - size.width) / 2.0;
        let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
        laid.paint(painter, Point::new(x, top), face_ink(cx, face, true), Antialias::Gray);
    }

    fn paint_boxed(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let Some(laid) = &self.text else { return };
        let direction = cx.direction();
        let size = laid.size();
        let x = from_start(bounds, direction, self.label_at, size.width);
        let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
        let ink = if self.shown.available { Token::Text } else { Token::Muted };
        laid.paint(painter, Point::new(x, top), cx.color(ink), Antialias::Gray);
        let left = from_start(bounds, direction, 0.0, BOX);
        let place = Rect::new(
            Point::new(left, bounds.top() + ((bounds.height() - BOX) / 2.0).round()),
            Size::new(BOX, BOX),
        );
        let (on, touch, available) = (self.kind.on, self.touch, self.shown.available);
        match self.kind.mark {
            Mark::Check => paint_box(cx, painter, place, on, touch, available),
            _ => paint_radio(cx, painter, place, on, touch, available),
        }
    }
}

impl AnyWidget for ItemWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ItemKind>() else { return };
        let (words, available, reason) =
            (self.words.clone(), self.shown.available, self.shown.reason.clone());
        let (on, mark, place) = (self.kind.on, self.kind.mark, self.kind.place);
        let acted = !same_act(&kind.act, &self.kind.act);
        let role = self.kind.role;
        let described = kind.description != self.kind.description;
        self.kind = kind.clone();
        self.read(cx.env);
        if words != self.words || mark != kind.mark {
            cx.relayout();
        } else if on != kind.on || available != self.shown.available || place != kind.place {
            cx.repaint();
            cx.accessibility_changed();
        }
        if described || reason != self.shown.reason || role != kind.role || acted {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        match self.kind.mark {
            Mark::Segment => self.lay_out_segment(cx, room),
            Mark::Radio | Mark::Check => self.lay_out_box(cx, room),
            Mark::Drawn => {
                let size = cx.measure(0, Constraints::loose(room.max));
                cx.place(0, Point::new(0.0, 0.0), size);
                room.fit(size)
            }
            Mark::Line => listed::lay_out_line(cx, room),
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| match self.kind.mark {
            Mark::Segment => self.paint_segment(cx, painter, bounds),
            Mark::Radio | Mark::Check => self.paint_boxed(cx, painter, bounds),
            Mark::Drawn => {
                if self.touch.hovered && self.shown.available {
                    let state = LookState { hovered: true, ..LookState::default() };
                    cx.item(painter, state, bounds.inset(-DRAWN_HOVER));
                }
                cx.paint_child(0, painter);
            }
            Mark::Line => {
                let hovered = self.touch.hovered && self.shown.available;
                let state = LookState { hovered, selected: self.kind.on, ..LookState::default() };
                cx.item(painter, state, bounds);
                cx.paint_child_of_item(0, state.selected, painter);
            }
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn selected(&self) -> bool {
        self.kind.on
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if !touched.activated {
            return Handled::Yes;
        }
        if let Some(activation) = self.kind.activation.clone()
            && self.is_activated_by(event)
        {
            cx.send(activation);
        } else if self.changes_on_press() {
            cx.send_edit(self.kind.act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(self.kind.role);
        node.set_name(self.kind.label.clone());
        if self.kind.mark == Mark::Drawn {
            node.leave_content_out();
            match &self.kind.description {
                Some(description) => node.set_description(description.clone()),
                None => node.set_undescribed(),
            }
        }
        if self.kind.mark == Mark::Line {
            node.leave_content_out();
            if let Some(trailing) = &self.kind.description {
                node.set_description(trailing.clone());
            }
        }
        if self.kind.on {
            node.set_state(State::Checked);
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// A button's face in `bounds` for a part of a strip, where a neighbor
/// joins its left side when `left` and its right when `right`.
///
/// The face is drawn wider than `bounds` toward a neighbor, so its rounded
/// corners fall outside the clip and the side that meets the neighbor is
/// straight; the line between the two is the border the part keeps there.
pub(super) fn joined_face(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    face: Face,
    left: bool,
    right: bool,
) {
    let reach = cx.token_size("corner.button") + 2.0;
    let grown = |joined: bool| if joined { reach } else { 0.0 };
    let wide = Rect::new(
        Point::new(bounds.left() - grown(left), bounds.top()),
        Size::new(bounds.width() + grown(left) + grown(right), bounds.height()),
    );
    painter.clip(&bounds, |painter| {
        button_face(cx, painter, wide, face, Emphasis::Plain);
        if left {
            paint_divider(cx, painter, bounds, face, false);
        }
    });
}

/// The line between a part of a strip and its neighbor on the left, or on
/// the right of the last part `at_right`.
pub(super) fn paint_divider(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    face: Face,
    at_right: bool,
) {
    let line = 1.0 + f64::from(cx.high_contrast());
    let x = if at_right { bounds.right() - line / 2.0 } else { bounds.left() + line / 2.0 };
    let divider = Line::new(Point::new(x, bounds.top()), Point::new(x, bounds.bottom()));
    painter.stroke(&divider, cx.color_named(face.border()), &StrokeStyle::new(line));
}

/// The radio button: a sunken circle with a dot of the accent's color
/// when `on`, lit as `touch` says while `available`.
fn paint_radio(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    place: Rect,
    on: bool,
    touch: Touch,
    available: bool,
) {
    let held = touch.pressed && touch.hovered && available;
    let hot = touch.hovered && available;
    let (top, bottom) = (cx.color(Token::Sunken), cx.color(Token::Background));
    painter.fill(&Circle::new(place.center(), BOX / 2.0), two_stops(&place, top, bottom));
    let border = match (held, hot) {
        (true, _) => "button.pressed.border",
        (false, true) => "button.hover.border",
        (false, false) => "field.border",
    };
    painter.stroke(
        &Circle::new(place.center(), BOX / 2.0 - 0.5),
        cx.color_named(border),
        &StrokeStyle::new(1.0),
    );
    if on {
        let dot = Rect::new(
            Point::new(place.center().x - DOT / 2.0, place.center().y - DOT / 2.0),
            Size::new(DOT, DOT),
        );
        let accent = cx.color(Token::Accent);
        let light = if cx.high_contrast() {
            accent
        } else {
            Color::mix(accent, Color::rgb8(255, 255, 255), 0.45)
        };
        painter.fill(&Circle::new(place.center(), DOT / 2.0), two_stops(&dot, light, accent));
    }
}
