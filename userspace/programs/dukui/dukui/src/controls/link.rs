// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `link(command)`: words that send their command when they are pressed
//! (section 12), for what leads somewhere, such as a line of code or a page
//! of help. A deed, such as Delete, is a `button`'s.
//!
//! The words are the command's label, or those of `.words(..)` where each
//! link of a list leads elsewhere; they are the link's name for the screen
//! reader too. They are in the link's color, with a line under them while
//! the pointer is over them, and as high as a row to press, so a link is as
//! easy to hit as a row. With `.caption()` they are small, for the end of a
//! caption, and as high as it. A command that `command_state` refuses is drawn dim
//! and does nothing, and its reason is on its node.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::{Shown, Touch, from_start, same_act};
use crate::Text;
use crate::access::{self, Action, Role};
use crate::command::{Commands, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Env;

/// A link, as `link(command)` makes it. `C` is the commands of the component
/// whose view holds it, and `G` the group the command is of.
pub struct Link<C, G> {
    command: G,
    words: Option<Text>,
    is_caption: bool,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A link that sends `command` when it is pressed.
#[track_caller]
pub fn link<C, G: Commands>(command: G) -> Link<C, G> {
    let made = MadeAt::here();
    Link { command, words: None, is_caption: false, made, _commands: PhantomData }
}

impl<C, G: Commands> Link<C, G> {
    /// Shows `words` in place of the command's label. They say where the
    /// link leads, for they are all the screen reader says of it.
    #[must_use]
    pub fn words(mut self, words: impl Into<Text>) -> Link<C, G> {
        self.words = Some(words.into());
        self
    }

    /// Makes the words as small as a caption and the link as high as one, for
    /// a link that ends a caption: "Three notes are new. See each".
    #[must_use]
    pub fn caption(mut self) -> Link<C, G> {
        self.is_caption = true;
        self
    }
}

impl<C: Uses<G>, G: Commands> IntoElement<C> for Link<C, G> {
    fn into_element(self) -> Element<C> {
        let act = Act::new(Rc::new(self.command), C::route());
        let kind = LinkKind { act, words: self.words, is_caption: self.is_caption };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}

#[derive(Clone)]
struct LinkKind {
    act: Act,
    words: Option<Text>,
    is_caption: bool,
}

impl ElementKind for LinkKind {
    fn name(&self) -> &'static str {
        "link"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(LinkWidget::new(self.clone(), cx.env))
    }
}

struct LinkWidget {
    kind: LinkKind,
    words: String,
    shortcut: Option<String>,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    /// How far under the link's top edge its words begin.
    top: f64,
}

impl LinkWidget {
    fn new(kind: LinkKind, env: &Env) -> LinkWidget {
        let mut widget = LinkWidget {
            kind,
            words: String::new(),
            shortcut: None,
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            top: 0.0,
        };
        widget.read(env);
        widget
    }

    /// What the window says of the command and its words.
    fn read(&mut self, env: &Env) {
        let label = || env.label(&*self.kind.act.command);
        self.words = self.kind.words.as_ref().map_or_else(label, |words| env.text(words));
        self.shortcut = env.spoken_shortcut(&*self.kind.act.command);
        self.shown = Shown::of(env, &self.kind.act);
    }

    fn is_pointed_at(&self) -> bool {
        self.touch.hovered && self.shown.available
    }
}

impl AnyWidget for LinkWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<LinkKind>() else { return };
        let same = same_act(&kind.act, &self.kind.act);
        let words = std::mem::take(&mut self.words);
        let was_caption = self.kind.is_caption;
        let (available, reason) = (self.shown.available, self.shown.reason.take());
        self.kind = kind.clone();
        self.read(cx.env);
        let is_as_it_was = available == self.shown.available && reason == self.shown.reason;
        if words != self.words || was_caption != self.kind.is_caption {
            cx.relayout();
        } else if !is_as_it_was {
            cx.repaint();
        } else if same {
            return;
        }
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let is_caption = self.kind.is_caption;
        let style = if is_caption { TextStyle::caption() } else { TextStyle::body() };
        let available = room.max.width.is_finite().then_some(room.max.width);
        let laid = cx.line(&self.words, &style, available);
        let Size { width, height } = laid.size();
        let height = if is_caption { height } else { cx.token_size("control-size.row") };
        let size = room.fit(Size::new(width, height));
        self.top = ((size.height - laid.size().height) / 2.0).round();
        self.text = Some(laid);
        size
    }

    fn baseline(&self) -> Option<f64> {
        self.text.as_ref().map(|laid| self.top + laid.first_baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.text else { return };
        let (bounds, size) = (cx.bounds(), laid.size());
        let is_pointed_at = self.is_pointed_at();
        let color = cx.ink(if is_pointed_at { Token::LinkHover } else { Token::Link });
        let x = from_start(bounds, cx.direction(), 0.0, size.width);
        let top = bounds.top() + self.top;
        painter.opacity(if self.shown.available { 1.0 } else { 0.6 }, |painter| {
            laid.paint(painter, Point::new(x, top), color, Antialias::Gray);
            if is_pointed_at {
                let below = Point::new(x, top + size.height - 1.0);
                painter.fill(&Rect::new(below, Size::new(size.width, 1.0)), color);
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
        node.set_role(Role::Link);
        match &self.kind.words {
            Some(words) => node.set_name(words.clone()),
            None => node.name_by_command(&*self.kind.act.command),
        }
        node.show_name();
        if let Some(keys) = &self.shortcut {
            node.set_shortcut(keys.clone());
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

#[cfg(test)]
mod tests;
