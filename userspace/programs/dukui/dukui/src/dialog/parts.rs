// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parts of a dialog that DukUI draws itself: its own Cancel and the
//! buttons of a question it asks (`OwnButton`), the task dialog's command
//! link, and the "Show details" line (section 20.3 of the design).
//!
//! An app's `.button(command)` is an ordinary `button`; these exist for
//! what has no command of the app's to be a button of: Cancel sends the
//! dismissal hook, which may be an internal command, and the answers of a
//! `confirm` question are the window's own.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, Options, TextStyle, Weight};
use dukui_tokens::Token;

use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::command::{AnyCommand, label_message};
use crate::controls::look::{
    Face, Shown, Touch, button_face, control_height, from_start, paint_cross, same_act,
    text_options,
};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::host::NoticeAnswer;
use crate::layout::{Align, Arrangement, Length, Space, arrange};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Effect, Event, EventCx, Focus, Handled, LayoutCx,
    PaintCx, UpdateCx,
};

/// Room between a button's edge and its label.
const PADDING: f64 = 10.0;

/// The same for one that is drawn as its words alone.
const WORDS_PADDING: f64 = 7.0;

/// Room around a command link's words.
const LINK_ACROSS: f64 = 12.0;
const LINK_DOWN: f64 = 7.0;

/// What pressing one of a dialog's own buttons does.
#[derive(Clone)]
pub(crate) enum Press {
    /// Sends this command, as a button of the app's does.
    Act(Act),
    /// Answers the question a `confirm` command asked: yes runs the
    /// command, no drops it.
    Confirm(bool),
    /// The button of the bar at the window's foot (`bar.rs`).
    Bar,
    /// Closes that bar.
    CloseBar,
    /// A button of a notice (`host/notices.rs`).
    Notice(NoticeAnswer),
}

impl Press {
    /// Does it, from a widget's event.
    pub(crate) fn fire(&self, cx: &mut EventCx<'_>) {
        match self {
            Press::Act(act) => cx.send(act.clone()),
            Press::Confirm(yes) => cx.effects.push(Effect::Confirmed(*yes)),
            Press::Bar => cx.effects.push(Effect::BarPressed),
            Press::CloseBar => cx.effects.push(Effect::BarClosed),
            Press::Notice(answer) => cx.effects.push(Effect::NoticeAnswered(*answer)),
        }
    }
}

/// How a button of DukUI's own is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dress {
    /// As a button of an app's.
    Framed,
    /// As the default button.
    Primary,
    /// Its label alone, in the color of a link, until the pointer is on it.
    Words,
    /// A cross in place of the label, as muted as a caption.
    Cross,
}

/// A button of a dialog's own: its label, what it does, and how it is
/// drawn.
#[derive(Clone)]
pub(crate) struct OwnButtonKind {
    pub(crate) label: Text,
    pub(crate) press: Press,
    pub(crate) dress: Dress,
}

/// The element of one of a dialog's own buttons.
pub(crate) fn own_button<C>(label: Text, press: Press, primary: bool) -> Element<C> {
    dressed_button(label, press, if primary { Dress::Primary } else { Dress::Framed })
}

/// The same drawn as `dress` says.
pub(crate) fn dressed_button<C>(label: Text, press: Press, dress: Dress) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(OwnButtonKind { label, press, dress })), Vec::new(), false)
}

impl ElementKind for OwnButtonKind {
    fn name(&self) -> &'static str {
        "dialog_button"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(OwnButton {
            label: cx.env.text(&self.label),
            kind: self.clone(),
            touch: Touch::default(),
            laid: None,
        })
    }
}

struct OwnButton {
    kind: OwnButtonKind,
    label: String,
    touch: Touch,
    laid: Option<Arc<Laid>>,
}

impl AnyWidget for OwnButton {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<OwnButtonKind>() else { return };
        let label = cx.env.text(&kind.label);
        let changed = label != self.label || kind.dress != self.kind.dress;
        self.kind = kind.clone();
        self.label = label;
        if changed {
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let (style, padding, least) = match self.kind.dress {
            Dress::Framed | Dress::Primary => {
                (TextStyle::body(), PADDING, cx.token_size("control-size.button-width"))
            }
            Dress::Words => (TextStyle::body().weight(Weight::Semibold), WORDS_PADDING, 0.0),
            Dress::Cross => return room.fit(Size::new(height, height)),
        };
        let available =
            room.max.width.is_finite().then(|| (room.max.width - 2.0 * padding).max(0.0));
        let laid = cx.line(&self.label, &style, available);
        let width = (laid.size().width + 2.0 * padding).max(least);
        self.laid = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dress = self.kind.dress;
        let bare = matches!(dress, Dress::Words | Dress::Cross);
        if !bare || self.touch.face() != Face::Rest {
            button_face(cx, painter, bounds, self.touch.face(), dress == Dress::Primary);
        }
        let ink = match dress {
            Dress::Framed | Dress::Primary => Token::Text,
            Dress::Words => Token::Link,
            Dress::Cross => {
                return paint_cross(painter, bounds.center(), (3.5, 1.5), cx.color(Token::Muted));
            }
        };
        let Some(laid) = &self.laid else { return };
        let width = laid.size().width;
        let x =
            from_start(bounds, cx.direction(), ((bounds.width() - width) / 2.0).max(0.0), width);
        let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
        laid.paint(painter, Point::new(x, top), cx.color(ink), Antialias::Gray);
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            self.kind.press.fire(cx);
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(self.kind.label.clone());
        node.add_action(Action::Default);
    }
}

/// A task dialog's command link: a button whose label is its command's,
/// with the Fluent message's `.tooltip` under it, the attribute a
/// command's longer words are in (section 9.1 lists no other).
#[derive(Clone)]
pub(crate) struct LinkKind {
    pub(crate) act: Act,
}

impl ElementKind for LinkKind {
    fn name(&self) -> &'static str {
        "command_link"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut link = CommandLink {
            kind: self.clone(),
            label: String::new(),
            description: None,
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            lines: Vec::new(),
        };
        link.read(cx.env);
        Box::new(link)
    }
}

struct CommandLink {
    kind: LinkKind,
    label: String,
    description: Option<String>,
    shown: Shown,
    touch: Touch,
    lines: Vec<Arc<Laid>>,
}

impl CommandLink {
    fn read(&mut self, env: &crate::window_tree::env::Env) {
        let command: &dyn AnyCommand = &*self.kind.act.command;
        self.label = env.label(command);
        self.description = env.command_attribute(command, "tooltip");
        self.shown = Shown::of(env, &self.kind.act);
    }
}

impl AnyWidget for CommandLink {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<LinkKind>() else { return };
        let changed = !same_act(&kind.act, &self.kind.act);
        let before = (self.label.clone(), self.description.clone(), self.shown.available);
        self.kind = kind.clone();
        self.read(cx.env);
        if changed || before != (self.label.clone(), self.description.clone(), self.shown.available)
        {
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 280.0 };
        let inner = (width - 2.0 * LINK_ACROSS).max(0.0);
        self.lines.clear();
        let mut height = 2.0 * LINK_DOWN;
        let label = cx.line(&self.label, &TextStyle::body(), Some(inner));
        height += label.size().height;
        self.lines.push(label);
        if let Some(description) = &self.description {
            let laid = cx.line(description, &TextStyle::caption(), Some(inner));
            height += laid.size().height;
            self.lines.push(laid);
        }
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            let face = if self.shown.available { self.touch.face() } else { Face::Rest };
            button_face(cx, painter, bounds, face, false);
            let mut top = bounds.top() + LINK_DOWN;
            for (index, laid) in self.lines.iter().enumerate() {
                let width = laid.size().width;
                let x = from_start(bounds, cx.direction(), LINK_ACROSS, width);
                let color = if index == 0 { Token::Link } else { Token::Muted };
                laid.paint(painter, Point::new(x, top), cx.color(color), Antialias::Gray);
                top += laid.size().height;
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
        node.set_name(label_message(&*self.kind.act.command));
        if let Some(description) = &self.description {
            node.set_description(Text::data(description));
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// A task dialog's details: a line that says "Show details", and the text
/// under it once the person has pressed it.
#[derive(Clone)]
pub(crate) struct DetailsKind {
    pub(crate) text: Text,
}

impl ElementKind for DetailsKind {
    fn name(&self) -> &'static str {
        "details"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Details {
            words: cx.env.text(&self.text),
            kind: self.clone(),
            open: false,
            touch: Touch::default(),
            heading: None,
            body: None,
        })
    }
}

struct Details {
    kind: DetailsKind,
    words: String,
    open: bool,
    touch: Touch,
    heading: Option<Arc<Laid>>,
    body: Option<Arc<Laid>>,
}

impl AnyWidget for Details {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<DetailsKind>() else { return };
        let words = cx.env.text(&kind.text);
        self.kind = kind.clone();
        if words != self.words {
            self.words = words;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 280.0 };
        let id = if self.open { "dukui-dialog-hide-details" } else { "dukui-dialog-show-details" };
        let title = cx.env().text(&Text::message(id));
        let heading = cx.line(&title, &TextStyle::body(), Some(width));
        let mut height = heading.size().height + 4.0;
        self.heading = Some(heading);
        self.body = None;
        if self.open {
            let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
            let laid = cx.shaper().layout(
                &self.words,
                &TextStyle::body(),
                &options,
                Some(width),
                cx.scale(),
            );
            height += laid.size().height;
            self.body = Some(laid);
        }
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let mut top = bounds.top();
        if let Some(heading) = &self.heading {
            let x = from_start(bounds, cx.direction(), 0.0, heading.size().width);
            heading.paint(painter, Point::new(x, top), cx.color(Token::Link), Antialias::Gray);
            top += heading.size().height + 4.0;
        }
        if let Some(body) = &self.body {
            let x = from_start(bounds, cx.direction(), 0.0, body.size().width);
            body.paint(painter, Point::new(x, top), cx.color(Token::Muted), Antialias::Gray);
        }
        if cx.ringed() {
            let ring = Rect::new(bounds.origin, Size::new(bounds.width(), self.heading_height()));
            painter.stroke(
                &ring,
                cx.color(Token::Focus),
                &dukui_render::stroke::StrokeStyle::new(1.0),
            );
        }
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.activated {
            self.open = !self.open;
            cx.relayout();
            cx.accessibility_changed();
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(Text::message(if self.open {
            "dukui-dialog-hide-details"
        } else {
            "dukui-dialog-show-details"
        }));
        node.set_state(if self.open { State::Expanded } else { State::Collapsed });
        if self.open {
            node.set_description(Text::data(&self.words));
        }
        node.add_action(Action::Default);
    }
}

impl Details {
    fn heading_height(&self) -> f64 {
        self.heading.as_ref().map_or(0.0, |laid| laid.size().height)
    }
}

/// How large a dialog's picture is, in logical pixels, and the room between
/// it and the words.
const ICON: f64 = 32.0;
const BESIDE_ICON: f64 = 14.0;

/// What a dialog `shown`s, beside the picture `icon`.
pub(super) fn beside_icon<C>(icon: &'static str, shown: Vec<Element<C>>) -> Element<C> {
    let picture = crate::icon::decorative(icon);
    let picture = picture.width(Length::Fixed(ICON)).height(Length::Fixed(ICON));
    let words = arrange(Arrangement::Col, shown).spacing(Space::Unrelated).width(Length::Fill);
    arrange(Arrangement::Row, vec![picture, words]).spacing(BESIDE_ICON).align(Align::Start)
}
