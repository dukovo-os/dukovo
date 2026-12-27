// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `button(command)`: a button that sends its command (section 12).
//!
//! The label, the name the screen reader reads and the shortcut it says
//! after the role ("Increment, button, Control+Up") come from the command.
//! A badge's count is read as its description, "3 unread", or as the
//! words `.badge_label` gives, as a list's row reads its badge, and a count
//! of 0 shows and reads nothing. `.content(element)` shows an element in
//! the button in place of the label, and the screen reader then reads the
//! content's texts as the button's value ("Calendar, button, 10:42 AM"). The face
//! is the spec's: at rest, under the pointer and pressed; `.primary()` is
//! the default button; a command that `command_state` refuses is drawn
//! dim and does nothing, and its reason is on its node and in its tip. A
//! button that is the header of something that shows and hides says which
//! by `.expanded(open)`.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle, Weight};

use super::badge;
use super::look::{
    Emphasis, Face, LookState, Shown, Touch, button_face, control_height, face_ink, from_start,
    in_the_middle, paint_icon, paint_on_face, same_act, underline,
};
use crate::access::{self, Action, Role};
use crate::command::{Commands, Uses, control_label};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::log;
use crate::render::Painter;
use crate::style::ControlSize;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Env;

/// Room between a button's edge and its label.
const PADDING: f64 = 10.0;
/// The same of a button over a scene, whose words are larger too, and of the
/// prominent one.
const SCENE_PADDING: f64 = 18.0;
const PROMINENT_PADDING: f64 = 26.0;
const SCENE_WORDS: f32 = 14.0;
const PROMINENT_WORDS: f32 = 15.5;

/// A button, as `button(command)` makes it. `C` is the commands of the
/// component whose view holds it, and `G` the group the command is of.
pub struct Button<C, G> {
    command: G,
    emphasis: Emphasis,
    flat: bool,
    icon_only: bool,
    badge: Option<u32>,
    badge_label: Option<Text>,
    expanded: Option<bool>,
    content: Option<Rc<Node>>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A button that sends `command` when it is pressed.
#[track_caller]
pub fn button<C, G: Commands>(command: G) -> Button<C, G> {
    Button {
        command,
        emphasis: Emphasis::Plain,
        flat: false,
        icon_only: false,
        badge: None,
        badge_label: None,
        expanded: None,
        content: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G: Commands> Button<C, G> {
    /// The main button of its page or dialog, with a blue edge. Give each
    /// only one.
    #[must_use]
    pub fn primary(mut self) -> Button<C, G> {
        self.emphasis = Emphasis::Primary;
        self
    }

    /// The one button that goes on: "Play again", "Go on". It is in the
    /// theme's highlight, so it is found at once over anything, and as high
    /// as `.control_size(..)` says, like any button: in a bar as the controls
    /// beside it, and over a picture or a game large, with
    /// `ControlSize::Scene`. A view has one; `.initial_focus()` makes it
    /// what Enter does.
    #[must_use]
    pub fn prominent(mut self) -> Button<C, G> {
        self.emphasis = Emphasis::Prominent;
        self
    }

    /// Looks like the row of a list and not like a button, as high as its
    /// `.content`: for the header of what opens under it in a list. One
    /// that is `.primary` is the chosen row.
    #[must_use]
    pub fn flat(mut self) -> Button<C, G> {
        self.flat = true;
        self
    }

    /// Shows the command's icon in place of its label, which is then its
    /// name and its tooltip.
    #[must_use]
    pub fn icon_only(mut self) -> Button<C, G> {
        self.icon_only = true;
        self
    }

    /// Shows a count at the end of the label, as a folder's unread mail;
    /// a count of 0 shows nothing. The screen reader reads it as "3
    /// unread".
    #[must_use]
    pub fn badge(mut self, count: u32) -> Button<C, G> {
        self.badge = Some(count);
        self
    }

    /// The words the screen reader reads in place of "3 unread", where the
    /// count is not of unread items: "2 waiting". The badge still shows
    /// the count. It comes after `.badge`.
    #[must_use]
    pub fn badge_label(mut self, label: impl Into<Text>) -> Button<C, G> {
        if self.badge.is_none() {
            log::bug(format_args!("`.badge_label` is for a button that `.badge` came before"));
        }
        self.badge_label = Some(label.into());
        self
    }

    /// Says that what the button shows and hides is shown, or is not, as
    /// the header of a disclosure does.
    #[must_use]
    pub fn expanded(mut self, open: bool) -> Button<C, G> {
        self.expanded = Some(open);
        self
    }

    /// Shows `element` in place of the label; the button's name is still
    /// the command's label.
    #[must_use]
    pub fn content(mut self, element: impl IntoElement<C>) -> Button<C, G> {
        self.content = Some(element.into_element().node);
        self
    }
}

impl<C: Uses<G>, G: Commands> IntoElement<C> for Button<C, G> {
    fn into_element(self) -> Element<C> {
        if cfg!(debug_assertions)
            && self.content.is_none()
            && !self.icon_only
            && control_label(&self.command).is_none()
        {
            log::bug(format_args!(
                "the button of `{}` would show no words: its command is `internal`, which has \
                 no label. Give it a message, or `.content(..)`; in a dialog use `.answer(..)`",
                self.command.id()
            ));
        }
        let made = self.made;
        let kind = ButtonKind {
            act: Act::new(Rc::new(self.command), C::route()),
            emphasis: self.emphasis,
            flat: self.flat,
            icon_only: self.icon_only,
            badge: self.badge.filter(|count| *count > 0),
            badge_label: self.badge_label,
            expanded: self.expanded,
        };
        let children = self.content.into_iter().map(Element::from_rc).collect();
        Element::new(Kind::Widget(Rc::new(kind)), children, false).made(made)
    }
}

#[derive(Clone)]
pub(crate) struct ButtonKind {
    act: Act,
    emphasis: Emphasis,
    flat: bool,
    icon_only: bool,
    /// The count its badge shows, which is never 0.
    badge: Option<u32>,
    badge_label: Option<Text>,
    expanded: Option<bool>,
}

impl ButtonKind {
    /// Whether it is the one button that goes on.
    pub(super) fn is_prominent(&self) -> bool {
        self.emphasis == Emphasis::Prominent
    }
}

impl ElementKind for ButtonKind {
    fn name(&self) -> &'static str {
        "button"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn shows_label(&self) -> bool {
        !self.icon_only
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ButtonWidget::new(self.clone(), cx.env))
    }
}

struct ButtonWidget {
    kind: ButtonKind,
    label: String,
    /// The command's first shortcut, as the screen reader says it.
    shortcut: Option<String>,
    /// The command's `.tooltip`, which the reader hears as a description.
    tooltip: Option<String>,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    badge: Option<Arc<Laid>>,
    has_content: bool,
    /// How large the icon of an icon-only button is drawn.
    icon_side: f64,
}

impl ButtonWidget {
    fn new(kind: ButtonKind, env: &Env) -> ButtonWidget {
        let mut widget = ButtonWidget {
            kind,
            label: String::new(),
            shortcut: None,
            tooltip: None,
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            badge: None,
            has_content: false,
            icon_side: 0.0,
        };
        widget.read(env);
        widget
    }

    /// What the window says of the command.
    fn read(&mut self, env: &Env) {
        self.label = env.label(&*self.kind.act.command);
        self.shortcut = env.spoken_shortcut(&*self.kind.act.command);
        self.tooltip = env.command_attribute(&*self.kind.act.command, "tooltip");
        self.shown = Shown::of(env, &self.kind.act);
    }

    fn face(&self) -> Face {
        if self.shown.available { self.touch.face() } else { Face::Rest }
    }

    /// How much it stands out: the default button does only while it can be
    /// pressed.
    fn emphasis(&self) -> Emphasis {
        match self.kind.emphasis {
            Emphasis::Primary if !self.shown.available => Emphasis::Plain,
            emphasis => emphasis,
        }
    }

    /// The color of its words on `face`.
    fn ink(&self, cx: &PaintCx<'_>, face: Face) -> Color {
        match self.kind.emphasis {
            Emphasis::Prominent => cx.color_named("button.prominent.text"),
            _ => face_ink(cx, face, self.shown.available),
        }
    }

    /// The room at both ends of its words, and their style, at `size`.
    fn words(&self, size: ControlSize) -> (f64, TextStyle) {
        let body = TextStyle::body();
        match (self.kind.emphasis, size) {
            (Emphasis::Prominent, ControlSize::Scene) => {
                (PROMINENT_PADDING, body.size(PROMINENT_WORDS).weight(Weight::Semibold))
            }
            (Emphasis::Prominent, _) => (PADDING, body.weight(Weight::Semibold)),
            (_, ControlSize::Scene) => (SCENE_PADDING, body.size(SCENE_WORDS)),
            _ => (PADDING, body),
        }
    }
}

impl AnyWidget for ButtonWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ButtonKind>() else { return };
        let (label, available, reason) =
            (self.label.clone(), self.shown.available, self.shown.reason.clone());
        let changed = !same_act(&kind.act, &self.kind.act)
            || (kind.emphasis, kind.flat, kind.icon_only, kind.badge, &kind.badge_label)
                != (
                    self.kind.emphasis,
                    self.kind.flat,
                    self.kind.icon_only,
                    self.kind.badge,
                    &self.kind.badge_label,
                );
        let turned = kind.expanded != self.kind.expanded;
        self.kind = kind.clone();
        self.read(cx.env);
        if turned {
            cx.accessibility_changed();
        }
        if changed || label != self.label {
            cx.relayout();
        } else if available != self.shown.available || reason != self.shown.reason {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.control_size();
        let height = control_height(cx.inherited.tokens, size);
        let (padding, style) = self.words(size);
        let least = cx.token_size("control-size.button-width");
        self.has_content = cx.len() > 0;
        self.badge = self.kind.badge.map(|count| badge::lay_out(cx, count));
        let badge = self.badge.as_ref().map_or(0.0, |laid| badge::GAP + badge::width(laid));
        if self.has_content {
            let most = if self.kind.flat { room.max.height } else { height };
            let inner = Size::new((room.max.width - 2.0 * padding).max(0.0), most);
            let content = cx.measure(0, Constraints::loose(inner));
            let height = if self.kind.flat { content.height.max(height) } else { height };
            let size = room.fit(Size::new((content.width + 2.0 * padding).max(least), height));
            let top = ((size.height - content.height) / 2.0).max(0.0);
            let start = ((size.width - content.width) / 2.0).max(0.0);
            cx.place(0, Point::new(start, top), content);
            return size;
        }
        if self.kind.icon_only {
            self.text = None;
            self.icon_side = cx.icon_size();
            return room.fit(Size::new(height, height));
        }
        let available =
            (room.max.width.is_finite()).then(|| (room.max.width - 2.0 * padding - badge).max(0.0));
        let laid = cx.line(&self.label, &style, available);
        let width = (laid.size().width + 2.0 * padding + badge).max(least);
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn baseline(&self) -> Option<f64> {
        None
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            let face = self.face();
            if self.kind.flat {
                let hovered = matches!(face, Face::Hover | Face::Pressed);
                let selected = self.kind.emphasis == Emphasis::Primary;
                let look = LookState { hovered, selected, ..LookState::default() };
                cx.item(painter, look, bounds);
            } else {
                button_face(cx, painter, bounds, face, self.emphasis());
            }
            if self.has_content {
                match self.kind.emphasis {
                    Emphasis::Prominent => cx.paint_children_on_highlight(painter),
                    _ => paint_on_face(cx, painter, face),
                }
                return;
            }
            if self.kind.icon_only {
                if let Some(icon) = self.kind.act.command.attributes().icon {
                    paint_icon(cx, painter, icon, in_the_middle(bounds, self.icon_side));
                }
                return;
            }
            let Some(laid) = &self.text else { return };
            let width = laid.size().width;
            let badge = self.badge.as_ref().map_or(0.0, |laid| badge::GAP + badge::width(laid));
            // In the middle of a button that is wider than its words.
            let mut start = ((bounds.width() - width - badge) / 2.0).round().max(PADDING);
            let direction = cx.direction();
            let x = from_start(bounds, direction, start, width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            let ink = self.ink(cx, face);
            laid.paint(painter, Point::new(x, top), ink, Antialias::Gray);
            if let Some(key) = cx.walk.env.shown_access_key(self.kind.act.command.id())
                && let Some(range) = key.underline.clone()
            {
                underline(painter, laid, Point::new(x, top), range, ink);
            }
            start += width + badge::GAP;
            if let Some(count) = &self.badge {
                let left = from_start(bounds, direction, start, badge::width(count));
                badge::paint(cx, painter, count, left, bounds);
            }
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.shown.available {
            cx.send(self.kind.act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_command(&*self.kind.act.command);
        if let Some(keys) = &self.shortcut {
            node.set_shortcut(keys.clone());
        }
        if let Some(count) = self.kind.badge {
            node.set_description(badge::spoken(count, self.kind.badge_label.as_ref()));
        }
        if let Some(tooltip) = &self.tooltip {
            node.add_to_description([Text::data(tooltip)]);
        }
        if self.has_content {
            node.read_content_as_value();
        } else if !self.kind.icon_only {
            node.show_name();
        }
        if let Some(open) = self.kind.expanded {
            node.set_state(if open { access::State::Expanded } else { access::State::Collapsed });
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}
