// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar at a window's foot that `cx.offer_undo(text)` and
//! `cx.show_note(text)` show (section 20.3 of the design): a short message
//! with an Undo button, or with the one button `.command(..)` gives a note.
//!
//! The bar is in the window, not a surface of its own. The host keeps what
//! it shows and when it goes (`host/dock.rs`) and draws it with these
//! elements: [`DockKind`] sits at the window's bottom edge and holds the bar
//! and the question a `confirm` command asks, and [`BarKind`] is the bar.
//! Its time is [`BASE`] lengthened by `system::accessibility().timeout(..)`.
//!
//! When the bar sits in the wrong place, compare the dock's `align_self`
//! with the root stack's placement of its children (`layout/layers.rs`).

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Options, TextStyle};
use dukui_tokens::Token;

use crate::Text;
use crate::access::{self, Role};
use crate::command::AnyCommand;
use crate::controls::look::{control_height, from_start, text_options};
use crate::dialog::{Press, own_button};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::ids::{Address, StepId};
use crate::layout::Align;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Effect, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, UpdateCx,
};

/// How long the bar stays for a message that takes no more than a glance,
/// before the person's setting lengthens it (the five seconds are the
/// undo bar's time in 04-api-start; section 17.4 gives no number).
pub(crate) const BASE: Duration = Duration::from_secs(5);

/// What `cx.offer_undo` and `cx.show_note` ask the window to show.
pub(crate) struct BarAsk {
    /// The message.
    pub(crate) text: Text,
    /// Whether it carries the Undo of the step just recorded.
    pub(crate) undo: bool,
    /// The step that Undo undoes: until the runtime shows the bar, the step
    /// of the command that asked. The bar's button runs only while that step
    /// is still the next.
    pub(crate) step: Option<StepId>,
    /// A note's one button: where its command goes, and the command.
    pub(crate) command: Option<(Address, Box<dyn AnyCommand>)>,
}

impl std::fmt::Debug for BarAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BarAsk")
            .field("text", &self.text)
            .field("undo", &self.undo)
            .field("step", &self.step)
            .field("command", &self.command.as_ref().map(|(_, command)| command.id()))
            .finish()
    }
}

/// Room around the bar's message and its button.
const PADDING: f64 = 8.0;

/// The bar: its message and, as its one child, its button if it has one.
#[derive(Clone)]
pub(crate) struct BarKind {
    pub(crate) text: Text,
    /// Whether it has a button, which Enter and Space press while the bar
    /// itself has the focus.
    pub(crate) has_button: bool,
}

/// The element of a bar with `text`, and `button` as its label and press.
pub(crate) fn bar<C>(text: Text, button: Option<(Text, Press)>) -> Element<C> {
    let has_button = button.is_some();
    let children =
        button.into_iter().map(|(label, press)| own_button::<C>(label, press, false)).collect();
    Element::new(Kind::Widget(Rc::new(BarKind { text, has_button })), children, false)
}

impl ElementKind for BarKind {
    fn name(&self) -> &'static str {
        "bar"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(BarWidget { kind: self.clone(), laid: None })
    }
}

struct BarWidget {
    kind: BarKind,
    laid: Option<std::sync::Arc<dukui_text::Laid>>,
}

impl AnyWidget for BarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<BarKind>() {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 320.0 };
        let least = control_height(cx.inherited.tokens, cx.control_size()) + 2.0 * PADDING;
        let mut button = Size::default();
        if cx.len() > 0 {
            button = cx.measure(0, Constraints::loose(Size::new(width / 2.0, least)));
        }
        let words = cx.env().text(&self.kind.text);
        let beside = if cx.len() > 0 { button.width + PADDING } else { 0.0 };
        let room_for_words = (width - 2.0 * PADDING - beside).max(0.0);
        // A message that does not fit beside its button takes more lines.
        let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
        let laid = cx.shaper().layout(
            &words,
            &TextStyle::body(),
            &options,
            Some(room_for_words),
            cx.scale(),
        );
        let height = least.max(laid.size().height + 2.0 * PADDING);
        self.laid = Some(laid);
        if cx.len() > 0 {
            // Places count from the start edge, which a right-to-left region
            // mirrors.
            let across = width - PADDING - button.width;
            cx.place(0, Point::new(across, (height - button.height) / 2.0), button);
        }
        Size::new(width, height)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&bounds, cx.color(Token::Area));
        let line = Rect::new(bounds.origin, Size::new(bounds.width(), 1.0));
        painter.fill(&line, cx.color(Token::AreaBorder));
        if let Some(laid) = &self.laid {
            let x = from_start(bounds, cx.direction(), PADDING, laid.size().width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            laid.paint(painter, Point::new(x, top), cx.color(Token::Text), Antialias::Gray);
        }
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn region(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        let presses = key.phase() == KeyPhase::Down
            && matches!(key.key(), Key::Named(Named::Enter | Named::Space));
        if presses && self.kind.has_button {
            cx.effects.push(Effect::BarPressed);
            return Handled::Yes;
        }
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Status);
        node.set_name(self.kind.text.clone());
    }
}

/// The window's foot: the bar, if there is one, and the question a
/// `confirm` command asks, which is a surface and takes no room.
#[derive(Clone, Copy)]
pub(crate) struct DockKind;

/// The element of the dock holding `bar` and `question`.
pub(crate) fn dock<C>(bar: Element<C>, question: Element<C>, chooser: Element<C>) -> Element<C> {
    let children = vec![bar, question, chooser];
    Element::new(Kind::Widget(Rc::new(DockKind)), children, false).align_self(Align::End)
}

impl ElementKind for DockKind {
    fn name(&self) -> &'static str {
        "dock"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(DockWidget)
    }
}

struct DockWidget;

impl AnyWidget for DockWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let bar = cx.measure(0, room.loosen());
        cx.place(0, Point::new(0.0, 0.0), bar);
        let none = Size::new(0.0, 0.0);
        let question = cx.measure(1, Constraints::tight(none));
        cx.place(1, Point::new(0.0, 0.0), question);
        let chooser = cx.measure(2, Constraints::tight(none));
        cx.place(2, Point::new(0.0, 0.0), chooser);
        room.fit(bar)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
