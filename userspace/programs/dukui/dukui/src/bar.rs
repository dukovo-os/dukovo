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
//! In a window with an element that `.holds_notes()` it is a small box over
//! that element's foot ([`Stands::InBox`]), with a button to close it. Its
//! time is [`Stands::time`] lengthened by
//! `system::accessibility().timeout(..)`.
//!
//! When the bar sits in the wrong place, compare the root's layout of its
//! dock (`host/palette/layer.rs`) with the place of the element that holds
//! the notes.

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
use crate::controls::look::{control_height, from_start, text_options, two_stops};
use crate::dialog::{Dress, Press, dressed_button};
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::ids::{Address, StepId};
use crate::layout::Align;
use crate::render::Painter;
use crate::style::{Border, Corner, Elevation, Outline};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Effect, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, UpdateCx,
};

/// How the bar stands in its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    /// Over the window's whole foot.
    AtFoot,
    /// In a small box over the foot of the element that holds the notes.
    InBox,
}

impl Stands {
    /// How long it stays for a message that takes no more than a glance,
    /// before the person's setting lengthens it: the five seconds are the
    /// undo bar's time in 04-api-start; section 17.4 gives no number. A box
    /// covers less and can be closed, so it stays longer.
    pub(crate) fn time(self) -> Duration {
        match self {
            Stands::AtFoot => Duration::from_secs(5),
            Stands::InBox => Duration::from_secs(8),
        }
    }
}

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

/// Room above and below the content of a box, how far it stays from the
/// edges of the element it is over, and the widest it is.
const BOX_DOWN: f64 = 4.0;
pub(crate) const BOX_GAP: f64 = 12.0;
const BOX_WIDEST: f64 = 560.0;

/// The bar: its message and, as its children, its button if it has one and
/// what closes a box.
#[derive(Clone)]
pub(crate) struct BarKind {
    text: Text,
    /// Whether it has a button, which Enter and Space press while the bar
    /// itself has the focus.
    has_button: bool,
    stands: Stands,
}

/// The element of a bar with `text`, and `button` as its label and press.
pub(crate) fn bar<C>(text: Text, button: Option<(Text, Press)>, stands: Stands) -> Element<C> {
    let has_button = button.is_some();
    let dress = match stands {
        Stands::AtFoot => Dress::Framed,
        Stands::InBox => Dress::Words,
    };
    let button = button.map(|(label, press)| dressed_button::<C>(label, press, dress));
    let close = (stands == Stands::InBox).then(|| {
        dressed_button(Text::message("dukui-notice-close"), Press::CloseBar, Dress::Cross)
    });
    let children = button.into_iter().chain(close).collect();
    let kind = BarKind { text, has_button, stands };
    let bar = Element::new(Kind::Widget(Rc::new(kind)), children, false);
    match stands {
        Stands::AtFoot => bar,
        Stands::InBox => bar
            .border(Border::Strong)
            .shadow(Elevation::Floating)
            .clip(Outline::Rounded(Corner::Field)),
    }
}

/// Whether an element of `view` holds the notes.
pub(crate) fn holds_notes(view: &Node) -> bool {
    view.modifiers.holds_notes || view.children.iter().any(|child| holds_notes(child))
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
        let boxed = self.kind.stands == Stands::InBox;
        let mut width = if room.max.width.is_finite() { room.max.width } else { 320.0 };
        if boxed {
            width = width.min(BOX_WIDEST);
        }
        let down = if boxed { BOX_DOWN } else { PADDING };
        let least = control_height(cx.inherited.tokens, cx.control_size()) + 2.0 * down;
        let room_for_button = Constraints::loose(Size::new(width / 2.0, least));
        let buttons: Vec<Size> =
            (0..cx.len()).map(|index| cx.measure(index, room_for_button)).collect();
        let words = cx.env().text(&self.kind.text);
        let beside: f64 = buttons.iter().map(|button| button.width + PADDING).sum();
        let room_for_words = (width - 2.0 * PADDING - beside).max(0.0);
        // A message that does not fit beside its button takes more lines.
        let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
        let lay_out = |across: f64| {
            cx.shaper().layout(&words, &TextStyle::body(), &options, Some(across), cx.scale())
        };
        let mut laid = lay_out(room_for_words);
        if boxed {
            // A box is as wide as what it holds. The words that read from
            // the right end where their room does.
            let across = laid.size().width.ceil();
            laid = lay_out(across);
            width = 2.0 * PADDING + across + beside;
        }
        let height = least.max(laid.size().height + 2.0 * down);
        self.laid = Some(laid);
        // Places count from the start edge, which a right-to-left region
        // mirrors.
        let mut across = width - PADDING - beside;
        for (index, button) in buttons.into_iter().enumerate() {
            across += PADDING;
            cx.place(index, Point::new(across, (height - button.height) / 2.0), button);
            across += button.width;
        }
        Size::new(width, height)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        match self.kind.stands {
            Stands::AtFoot => {
                painter.fill(&bounds, cx.color(Token::Area));
                let line = Rect::new(bounds.origin, Size::new(bounds.width(), 1.0));
                painter.fill(&line, cx.color(Token::AreaBorder));
            }
            Stands::InBox => {
                let [top, bottom] = ["tooltip.fill.1", "tooltip.fill.2"];
                let ground = two_stops(&bounds, cx.color_named(top), cx.color_named(bottom));
                painter.fill(&bounds, ground);
            }
        }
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
