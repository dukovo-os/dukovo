// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `toggle(value, make)`: a check box, `.switch()`, `.as_button()` or
//! `.as_option()` (sections 10.1 and 12). `.bare()` leaves the label of the
//! first two to what stands beside them.
//!
//! The control shows the value it is given and keeps none of its own: when
//! the person changes it, the command `make` gave for the value that
//! shows is sent with the other value in its value field, and the view
//! that follows shows what the state holds. A switch is a rounded track
//! that fills blue when on, with a glossy thumb; a toggle button stays
//! pressed while it is on, in the pressed-button colors; an option is round
//! at its ends and filled while it is on. Where the room is too narrow for the
//! label of a check box or a switch, the label wraps.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_render::painter::Shadow;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::{
    Emphasis, Face, LookState, Shown, Touch, at_start, button_face, control_height, face_ink,
    from_start, option_face, option_height, paint_icon, paint_on_face, same_act, two_stops,
};
use crate::TickState;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::render::{Paint, Painter};
use crate::style::Outline;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Env;

/// How the value shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Check,
    Switch,
    Button,
    /// A round one, which says how the button beside it does its work.
    Option,
    /// A button that is pressed while its popover is up.
    Opener,
}

/// The side of a check box, in logical pixels.
pub(crate) const BOX: f64 = 13.0;

/// How much of a check box shows that cannot be changed, from 0 to 1.
pub(crate) const DIM: f32 = 0.6;

/// The switch's track, and the room between the track's end and the thumb.
const TRACK: Size = Size::new(31.0, 17.0);
const THUMB: f64 = 13.0;
const THUMB_PRESSED: f64 = 17.0;
const THUMB_INSET: f64 = 2.0;

/// Room between a label and the box or the switch beside it.
pub(super) const GAP: f64 = 5.0;

/// The least side of what a press on a toggle without its label counts in.
const TARGET: f64 = 24.0;

/// Room between a button's edge and what it shows, and between an option's icon
/// and its words, and how large that icon is.
const PADDING: f64 = 10.0;
const ICON_GAP: f64 = 4.0;
const ICON: f64 = 12.0;

/// A toggle, as `toggle(value, make)` makes it.
pub struct Toggle<C, G> {
    value: bool,
    command: G,
    other: G,
    look: Look,
    /// Whether what stands beside it says what it is for, in place of a label.
    bare: bool,
    /// Whether a check box shows that only some of what it stands for is on.
    partly: bool,
    content: Option<Rc<Node>>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a check box, on while `value` is true. A change sends the command `make` gives for it.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in
/// the command's value field, naming the command.
#[track_caller]
pub fn toggle<C, G>(value: bool, make: impl Fn(bool) -> G) -> Toggle<C, G>
where
    G: Commands + SetsValue<bool>,
{
    let command = make(value);
    let other = command.clone().with_value(!value);
    debug_assert!(
        other == make(!value),
        "the `make` of the toggle for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for either value"
    );
    Toggle {
        value,
        command,
        other,
        look: Look::Check,
        bare: false,
        partly: false,
        content: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G: Commands> Toggle<C, G> {
    /// Shows a switch: for a setting that holds at once, with no **OK**
    /// after it.
    #[must_use]
    pub fn switch(mut self) -> Toggle<C, G> {
        self.look = Look::Switch;
        self
    }

    /// Shows the check box or the switch without its label, for a column of
    /// them whose lines say what each is for. The label stays its name for a
    /// screen reader, so give it one of its own with `.accessible_name(..)`
    /// where several lines have the same command. A press counts all around
    /// the box, in a square that a finger hits.
    #[must_use]
    pub fn bare(mut self) -> Toggle<C, G> {
        self.bare = true;
        self
    }

    /// While `partly`, a check box shows a dash, for a box that stands for
    /// several things of which some are on, and a change turns it on:
    /// `make` is called with true, whatever the value is.
    #[must_use]
    pub fn partly(mut self, partly: bool) -> Toggle<C, G>
    where
        G: SetsValue<bool>,
    {
        if partly {
            self.other = self.command.clone().with_value(true);
            self.command = self.command.with_value(false);
            self.value = false;
        }
        self.partly = partly;
        self
    }

    /// Shows a button that stays pressed while the value is on.
    #[must_use]
    pub fn as_button(mut self) -> Toggle<C, G> {
        self.look = Look::Button;
        self
    }

    /// Shows an option of what a button beside it does, such as what a
    /// picture is taken of beside **Take it**: round at its ends and filled
    /// while the value is on, so that the square button stands out as the one
    /// that acts. The command's icon, if it has one, stands before the label.
    #[must_use]
    pub fn as_option(mut self) -> Toggle<C, G> {
        self.look = Look::Option;
        self
    }

    /// Shows a button that opens a popover, pressed while the value is on.
    pub(crate) fn opener(mut self) -> Toggle<C, G> {
        self.look = Look::Opener;
        self
    }

    /// Shows `element` in a toggle button or an option in place of the label,
    /// which stays its name.
    #[must_use]
    pub fn content(mut self, element: impl IntoElement<C>) -> Toggle<C, G> {
        self.content = Some(element.into_element().node);
        self
    }
}

impl<C: Uses<G>, G: Commands> IntoElement<C> for Toggle<C, G> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let route = C::route();
        let kind = ToggleKind {
            value: self.value,
            shown: Act::new(Rc::new(self.command), route),
            change: Act::new(Rc::new(self.other), route),
            look: self.look,
            bare: self.bare,
            partly: self.partly && self.look == Look::Check,
        };
        let is_option = kind.look == Look::Option;
        let children = self.content.into_iter().map(Element::from_rc).collect();
        let element = Element::new(Kind::Widget(Rc::new(kind)), children, false).made(made);
        if is_option { element.modified(|m| m.ring = Some(Outline::Capsule)) } else { element }
    }
}

#[derive(Clone)]
pub(crate) struct ToggleKind {
    value: bool,
    /// The command made for the value that shows: it names the control.
    shown: Act,
    /// The command with the other value, which a change sends.
    change: Act,
    look: Look,
    /// Whether what stands beside it says what it is for, in place of a label.
    bare: bool,
    partly: bool,
}

impl ElementKind for ToggleKind {
    fn name(&self) -> &'static str {
        "toggle"
    }

    /// A key of the command's shortcut flips the toggle, as a click does.
    fn command(&self) -> Option<&Act> {
        Some(&self.change)
    }

    fn shows_label(&self) -> bool {
        true
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ToggleWidget::new(self.clone(), cx.env))
    }
}

struct ToggleWidget {
    kind: ToggleKind,
    label: String,
    /// The command's first shortcut, as the screen reader says it.
    shortcut: Option<String>,
    /// The command's `.tooltip`, which the reader hears as a description.
    tooltip: Option<String>,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    /// The icon before an option's label, if the set has it.
    icon_shown: Option<&'static str>,
    has_content: bool,
    /// Where the label's left edge sits from the start edge, and where the
    /// indicator does.
    label_at: f64,
    indicator_at: f64,
}

impl ToggleWidget {
    fn new(kind: ToggleKind, env: &Env) -> ToggleWidget {
        let mut widget = ToggleWidget {
            kind,
            label: String::new(),
            shortcut: None,
            tooltip: None,
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            icon_shown: None,
            has_content: false,
            label_at: 0.0,
            indicator_at: 0.0,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        self.label = env.label(&*self.kind.shown.command);
        self.shortcut = env.spoken_shortcut(&*self.kind.shown.command);
        self.tooltip = env.command_attribute(&*self.kind.shown.command, "tooltip");
        self.shown = Shown::of(env, &self.kind.change);
    }

    /// The icon that stands before the label: an option's alone.
    fn icon(&self) -> Option<&'static str> {
        let icon = || self.kind.shown.command.attributes().menu_icon();
        (self.kind.look == Look::Option).then(icon).flatten()
    }

    fn lay_out_button(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let (tokens, size) = (cx.inherited.tokens, cx.control_size());
        let (height, least, style) = if self.kind.look == Look::Option {
            (option_height(tokens, size), 0.0, TextStyle::caption())
        } else {
            let least = cx.token_size("control-size.button-width");
            (control_height(tokens, size), least, TextStyle::body())
        };
        let around = 2.0 * PADDING;
        self.has_content = cx.len() > 0;
        if self.has_content {
            let inner = Size::new((room.max.width - around).max(0.0), height);
            let content = cx.measure(0, Constraints::loose(inner));
            let size = room.fit(Size::new((content.width + around).max(least), height));
            let at = Point::new(
                ((size.width - content.width) / 2.0).max(0.0),
                ((size.height - content.height) / 2.0).max(0.0),
            );
            cx.place(0, at, content);
            return size;
        }
        self.icon_shown = self.icon().filter(|name| cx.env().icons.get(name).is_some());
        let around = around + self.icon_shown.map_or(0.0, |_| ICON + ICON_GAP);
        let available = room.max.width.is_finite().then(|| (room.max.width - around).max(0.0));
        let laid = cx.line(&self.label, &style, available);
        let width = (laid.size().width + around).max(least);
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn lay_out_row(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let switch = self.kind.look == Look::Switch;
        let indicator = if switch { TRACK } else { Size::new(BOX, BOX) };
        let row = cx.token_size("control-size.row");
        if self.kind.bare {
            let size = Size::new(indicator.width.max(TARGET), row.max(TARGET));
            self.text = None;
            self.indicator_at = ((size.width - indicator.width) / 2.0).round();
            return room.fit(size);
        }
        let available =
            room.max.width.is_finite().then(|| (room.max.width - indicator.width - GAP).max(0.0));
        let mut laid = cx.line(&self.label, &TextStyle::body(), available);
        if let Some(available) = available.filter(|_| laid.truncated()) {
            laid = cx.lines(&self.label, &TextStyle::body(), available);
        }
        let natural = laid.size().width + GAP + indicator.width;
        let width = natural.max(if room.min.width.is_finite() { room.min.width } else { 0.0 });
        let height = laid.size().height.max(indicator.height).max(row);
        if switch {
            self.label_at = 0.0;
            self.indicator_at = width - indicator.width;
        } else {
            self.indicator_at = 0.0;
            self.label_at = indicator.width + GAP;
        }
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }
}

impl AnyWidget for ToggleWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ToggleKind>() else { return };
        let (label, available, reason) =
            (self.label.clone(), self.shown.available, self.shown.reason.clone());
        let (value, look) = (self.kind.value, self.kind.look);
        let changed = !same_act(&kind.change, &self.kind.change)
            || kind.look != look
            || kind.bare != self.kind.bare;
        let value_changed = kind.value != value || kind.partly != self.kind.partly;
        self.kind = kind.clone();
        self.read(cx.env);
        if changed || label != self.label {
            cx.relayout();
        } else if value_changed || available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        match self.kind.look {
            Look::Button | Look::Option | Look::Opener => self.lay_out_button(cx, room),
            Look::Check | Look::Switch => self.lay_out_row(cx, room),
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = match (self.shown.available, self.kind.look, cx.high_contrast()) {
            (true, _, _) | (false, Look::Switch, true) => 1.0,
            (false, Look::Switch, false) => 0.55,
            (false, _, _) => DIM,
        };
        painter.opacity(dim, |painter| match self.kind.look {
            Look::Button | Look::Opener => self.paint_button(cx, painter, bounds),
            Look::Option => self.paint_option(cx, painter, bounds),
            Look::Check => self.paint_row(cx, painter, bounds, paint_check),
            Look::Switch => self.paint_row(cx, painter, bounds, paint_switch),
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let flips = match event {
            Event::Action(Action::Expand) if self.kind.look == Look::Opener => !self.kind.value,
            Event::Action(Action::Collapse) if self.kind.look == Look::Opener => self.kind.value,
            _ => {
                let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
                if touched.changed {
                    cx.repaint();
                }
                touched.activated
            }
        };
        if flips && self.shown.available {
            cx.send_edit(self.kind.change.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(match self.kind.look {
            Look::Check => Role::CheckBox,
            Look::Switch => Role::Switch,
            Look::Button | Look::Option => Role::ToggleButton,
            Look::Opener => Role::PopupButton,
        });
        node.name_by_command(&*self.kind.shown.command);
        if let Some(keys) = &self.shortcut {
            node.set_shortcut(keys.clone());
        }
        if let Some(tooltip) = &self.tooltip {
            node.add_to_description([crate::text::Text::data(tooltip)]);
        }
        match (self.kind.look, self.kind.value) {
            (Look::Opener, true) => {
                node.set_state(State::Expanded);
                node.add_action(Action::Collapse);
            }
            (Look::Opener, false) => {
                node.set_state(State::Collapsed);
                node.add_action(Action::Expand);
            }
            (_, true) => node.set_state(State::Checked),
            (_, false) if self.kind.partly => node.set_state(State::Mixed),
            (_, false) => {}
        }
        if self.has_content {
            node.read_content_as_value();
        } else if !self.kind.bare {
            node.show_name();
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

impl ToggleWidget {
    fn paint_button(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let face = match (self.kind.value, self.touch.face()) {
            (true, _) => Face::Pressed,
            (false, face) => face,
        };
        let face = if self.shown.available {
            face
        } else if self.kind.value {
            Face::Pressed
        } else {
            Face::Rest
        };
        button_face(cx, painter, bounds, face, Emphasis::Plain);
        if self.has_content {
            paint_on_face(cx, painter, face);
            return;
        }
        let Some(laid) = &self.text else { return };
        let width = laid.size().width;
        let start = ((bounds.width() - width) / 2.0).round().max(10.0);
        let x = from_start(bounds, cx.direction(), start, width);
        let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
        laid.paint(painter, Point::new(x, top), face_ink(cx, face, true), Antialias::Gray);
    }

    fn paint_option(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let touch = self.touch;
        let state = LookState {
            hovered: touch.hovered && self.shown.available,
            pressed: touch.pressed && self.shown.available,
            selected: self.kind.value,
            ..LookState::default()
        };
        option_face(cx, painter, bounds, state);
        if self.has_content {
            cx.paint_children_of_item(cx.high_contrast() && state.selected, painter);
            return;
        }
        let Some(laid) = &self.text else { return };
        let before = self.icon_shown.map_or(0.0, |_| ICON + ICON_GAP);
        let size = laid.size();
        let start = ((bounds.width() - size.width - before) / 2.0).round().max(PADDING);
        if let Some(icon) = self.icon_shown {
            paint_icon(cx, painter, icon, at_start(bounds, cx.direction(), start, ICON));
        }
        let x = from_start(bounds, cx.direction(), start + before, size.width);
        let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
        laid.paint(painter, Point::new(x, top), cx.item_ink(state), Antialias::Gray);
    }

    /// Draws the label and the indicator `draw` makes, which are at the
    /// start and the end of the row in the order the look sets.
    fn paint_row(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        bounds: Rect,
        draw: fn(&ToggleWidget, &PaintCx<'_>, &mut Painter<'_>, Rect),
    ) {
        let direction = cx.direction();
        let mut below = 0.0;
        if let Some(laid) = &self.text {
            let size = laid.size();
            let x = from_start(bounds, direction, self.label_at, size.width);
            let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
            let ink = if self.shown.available { Token::Text } else { Token::Muted };
            laid.paint(painter, Point::new(x, top), cx.color(ink), Antialias::Gray);
            // Beside a label of several lines the indicator is at the first one.
            below = laid.lines().last().map_or(0.0, |last| last.top).round();
        }
        let indicator = if self.kind.look == Look::Switch { TRACK } else { Size::new(BOX, BOX) };
        let left = from_start(bounds, direction, self.indicator_at, indicator.width);
        let place = Rect::new(
            Point::new(
                left,
                bounds.top() + ((bounds.height() - below - indicator.height) / 2.0).round(),
            ),
            indicator,
        );
        draw(self, cx, painter, place);
    }
}

/// The check box of a toggle.
fn paint_check(toggle: &ToggleWidget, cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect) {
    let state = if toggle.kind.partly { TickState::Partly } else { toggle.kind.value.into() };
    paint_box(cx, painter, place, state, toggle.touch, toggle.shown.available);
}

/// Draws a check box in `place` for an item of a collection, checked when it
/// is `chosen`, and lit while the pointer is over the item.
pub(crate) fn paint_check_box(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    place: Rect,
    (chosen, hovered): (bool, bool),
) {
    paint_tick_box(cx, painter, place, chosen.into(), (hovered, true));
}

/// Draws a check box in `place` for a row's tick, lit while the pointer is
/// over it and it is available. One that is not is drawn in [`DIM`].
pub(crate) fn paint_tick_box(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    place: Rect,
    state: TickState,
    (hovered, available): (bool, bool),
) {
    let touch = Touch { hovered, ..Touch::default() };
    paint_box(cx, painter, place, state, touch, available);
}

/// What a check box of `state` has in it: a tick, or a dash where only some of
/// what it stands for is on.
fn mark(state: TickState, place: Rect) -> Path {
    let mut path = Path::new();
    match state {
        TickState::Off => {}
        TickState::On => {
            path.move_to(Point::new(place.left() + 3.0, place.top() + 6.5));
            path.line_to(Point::new(place.left() + 5.5, place.top() + 9.0));
            path.line_to(Point::new(place.left() + 10.0, place.top() + 3.5));
        }
        TickState::Partly => {
            path.move_to(Point::new(place.left() + 3.5, place.top() + 6.5));
            path.line_to(Point::new(place.left() + 9.5, place.top() + 6.5));
        }
    }
    path
}

/// The check box: a sunken square, filled with the slider's blue when its
/// `state` is not off, and lit as `touch` says while `available`.
pub(super) fn paint_box(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    place: Rect,
    state: TickState,
    touch: Touch,
    available: bool,
) {
    let radius = cx.token_size("corner.field");
    let outline = RoundedRect::new(place, radius);
    let held = touch.pressed && touch.hovered && available;
    let hot = touch.hovered && available;
    let on = state != TickState::Off;
    if on {
        let (top, bottom) = (cx.color_named("slider.fill.1"), cx.color_named("slider.fill.2"));
        let paint: Paint =
            if cx.high_contrast() { top.into() } else { two_stops(&place, top, bottom).into() };
        painter.fill(&outline, paint);
        let style = StrokeStyle::new(2.0).cap(Cap::Round).join(Join::Round);
        painter.stroke(&mark(state, place), cx.color(Token::OnAccent), &style);
    } else {
        let (top, bottom) = (cx.color(Token::Sunken), cx.color(Token::Background));
        painter.fill(&outline, two_stops(&place, top, bottom));
    }
    let border = match (on, held, hot) {
        (true, _, _) => "slider.fill.2",
        (false, true, _) => "button.pressed.border",
        (false, false, true) => "button.hover.border",
        (false, false, false) => "field.border",
    };
    let edge = RoundedRect::new(place.inset(0.5), radius);
    painter.stroke(&edge, cx.color_named(border), &StrokeStyle::new(1.0));
}

/// The switch: a track that fills with the slider's blue when on, and a
/// thumb that stretches while it is pressed.
fn paint_switch(toggle: &ToggleWidget, cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect) {
    let on = toggle.kind.value;
    let high = cx.high_contrast();
    let available = toggle.shown.available;
    let held = toggle.touch.pressed && toggle.touch.hovered && available;
    let hot = toggle.touch.hovered && available;
    let track = RoundedRect::new(place, place.height() / 2.0);
    if on {
        let (top, bottom) = (cx.color_named("slider.fill.1"), cx.color_named("slider.fill.2"));
        let paint: Paint = if high { top.into() } else { two_stops(&place, top, bottom).into() };
        painter.fill(&track, paint);
    } else {
        painter
            .fill(&track, two_stops(&place, cx.color(Token::Sunken), cx.color(Token::Background)));
    }
    let border = match (on, hot) {
        (true, _) => cx.color_named("slider.fill.2"),
        (false, true) => cx.color_named("button.hover.border"),
        (false, false) => cx.color(Token::Control),
    };
    let dashed = high && !available;
    let line =
        if dashed { StrokeStyle::new(1.0).dashes(&[3.0, 2.0]) } else { StrokeStyle::new(1.0) };
    painter.stroke(&RoundedRect::new(place.inset(0.5), place.height() / 2.0 - 0.5), border, &line);
    // The thumb sits at the end of the track when on, at the start when off,
    // whichever way the region reads.
    let width = if held { THUMB_PRESSED } else { THUMB };
    let from = if on { place.width() - THUMB_INSET - width } else { THUMB_INSET };
    let left = from_start(place, cx.direction(), from, width);
    let thumb = Rect::new(
        Point::new(left, place.top() + (place.height() - THUMB) / 2.0),
        Size::new(width, THUMB),
    );
    let outline = RoundedRect::new(thumb, THUMB / 2.0);
    painter.shadow(
        &outline,
        &Shadow::new(Vector::new(0.0, 1.0), 2.0, Color::rgb8(0, 0, 0).with_alpha(0.3)),
    );
    if high {
        let fill = if hot && !on { "button.fill.1" } else { "slider.thumb.1" };
        painter.fill(&outline, cx.color_named(fill));
    } else if held {
        painter.fill(
            &outline,
            super::look::four_stops(
                &thumb,
                ["button.pressed.1", "button.pressed.2", "button.pressed.3", "button.pressed.4"]
                    .map(|name| cx.color_named(name)),
            ),
        );
    } else if on {
        let (top, bottom) = (cx.color_named("slider.thumb.1"), cx.color_named("slider.thumb.2"));
        painter.fill(&outline, two_stops(&thumb, top, bottom));
    } else {
        let colors = if hot {
            ["button.hover.1", "button.hover.2", "button.hover.3", "button.hover.4"]
        } else {
            ["button.fill.1", "button.fill.2", "button.fill.3", "button.fill.4"]
        };
        painter.fill(
            &outline,
            super::look::four_stops(&thumb, colors.map(|name| cx.color_named(name))),
        );
    }
    let edge = match (on, held, high) {
        (true, _, true) => "slider.thumb.1",
        (true, _, false) => "slider.thumb.border",
        (false, true, _) => "button.pressed.border",
        (false, false, _) => "slider.thumb.border",
    };
    let thumb_edge = if high && !on { "slider.thumb.border" } else { edge };
    let stroke = if high { 2.0 } else { 1.0 };
    painter.stroke(
        &RoundedRect::new(thumb.inset(stroke / 2.0), THUMB / 2.0 - stroke / 2.0),
        cx.color_named(thumb_edge),
        &StrokeStyle::new(stroke),
    );
}
