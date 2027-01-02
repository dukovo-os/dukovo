// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar at a window's foot that `cx.offer_undo(text)` and
//! `cx.show_note(text)` show (section 20.3 of the design): a short message
//! with an Undo button, or with the one button `.command(..)` gives a note.
//!
//! The bar is in the window, not a surface of its own. The host keeps what
//! it shows and when it goes (`host/dock.rs`) and draws it with these
//! elements: [`DockKind`] holds the bar and the question a `confirm` command
//! asks, [`BarKind`] is the bar, and [`CloseKind`] the close mark of one with a button.
//! The bar is as wide as what it says and floats over the window's content,
//! centered, [`FOOT`] above the window's bottom edge, or above that of the
//! element that `.holds_notes()`. Its time is [`BASE`], unless a note says
//! another, lengthened by `system::accessibility().timeout(..)`.
//!
//! When the bar sits in the wrong place, look at where the window's root
//! puts the dock (`host/palette/layer.rs`).

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Options, TextStyle};
use dukui_tokens::Token;

use crate::Text;
use crate::access::{self, Action, Role};
use crate::command::AnyCommand;
use crate::controls::look::{
    Emphasis, Touch, control_height, from_start, paint_cross, text_options, two_stops,
};
use crate::dialog::{Press, own_button};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::ids::{Address, StepId};
use crate::render::Painter;
use crate::style::{Corner, Elevation, Outline};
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
    /// How long it stays, before the person's setting lengthens it.
    pub(crate) time: Duration,
}

impl std::fmt::Debug for BarAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BarAsk")
            .field("text", &self.text)
            .field("undo", &self.undo)
            .field("step", &self.step)
            .field("command", &self.command.as_ref().map(|(_, command)| command.id()))
            .field("time", &self.time)
            .finish()
    }
}

/// Room between the bar and the window's edges, and the least room beside it.
pub(crate) const FOOT: f64 = 8.0;

/// Room in the bar: before its message, between its parts, after its last
/// button, and above and below.
const START: f64 = 13.0;
const GAP: f64 = 13.0;
const END: f64 = 8.0;
const DOWN: f64 = 6.0;

/// The bar: its message and, as its children, its button if it has one and
/// its close mark.
#[derive(Clone)]
pub(crate) struct BarKind {
    pub(crate) text: Text,
    /// Whether it has a button, which Enter and Space press while the bar
    /// itself has the focus.
    pub(crate) has_button: bool,
}

/// The element of a bar with `text`, and `button` as its label and press.
/// One with a button can be closed, as it covers what is under it for as
/// long as the person may want the button.
pub(crate) fn bar<C>(text: Text, button: Option<(Text, Press)>) -> Element<C> {
    let has_button = button.is_some();
    let button = button.map(|(label, press)| own_button::<C>(label, press, Emphasis::Plain));
    let close =
        has_button.then(|| Element::new(Kind::Widget(Rc::new(CloseKind(None))), Vec::new(), false));
    let children = button.into_iter().chain(close).collect();
    Element::new(Kind::Widget(Rc::new(BarKind { text, has_button })), children, false)
        .clip(Outline::Rounded(Corner::Menu))
        .shadow(Elevation::Floating)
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
        let most = room.max.width;
        let tall = control_height(cx.inherited.tokens, cx.control_size());
        let own = Constraints::loose(Size::new(most / 2.0, tall));
        let parts: Vec<Size> = (0..cx.len()).map(|index| cx.measure(index, own)).collect();
        let beside: f64 = parts.iter().map(|part| GAP + part.width).sum();
        let around = START + if parts.is_empty() { START } else { END };
        let words = cx.env().text(&self.kind.text);
        // A message that does not fit beside its button takes more lines.
        let room_for_words = most.is_finite().then(|| (most - around - beside).max(0.0));
        let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
        let scale = cx.scale();
        let laid = cx.shaper().layout(&words, &TextStyle::body(), &options, room_for_words, scale);
        let text = laid.size();
        self.laid = Some(laid);
        let inner = parts.iter().map(|part| part.height).fold(text.height, f64::max);
        let height = inner + 2.0 * DOWN;
        // Places count from the start edge, which a right-to-left region
        // mirrors.
        let mut across = START + text.width.ceil();
        for (index, part) in parts.into_iter().enumerate() {
            across += GAP;
            cx.place(index, Point::new(across, ((height - part.height) / 2.0).round()), part);
            across += part.width;
        }
        room.fit(Size::new(text.width.ceil() + beside + around, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let radius = cx.token_size("corner.menu");
        let fill =
            two_stops(&bounds, cx.color_named("tooltip.fill.1"), cx.color_named("tooltip.fill.2"));
        painter.fill(&RoundedRect::new(bounds, radius), fill);
        let line = 1.0 + f64::from(cx.high_contrast());
        painter.stroke(
            &RoundedRect::new(bounds.inset(line / 2.0), radius),
            cx.color(Token::Control),
            &StrokeStyle::new(line),
        );
        if let Some(laid) = &self.laid {
            let x = from_start(bounds, cx.direction(), START, laid.size().width);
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

/// The side of the close mark's cross, and the room beside it, which make it
/// as wide as a finger needs: the bar takes the touches beside it.
const CROSS: f64 = 8.0;
const CROSS_ROOM: f64 = 8.0;

/// The close mark at the end of a bar with a button, which takes it down, or
/// the one that sends this.
#[derive(Clone)]
struct CloseKind(Option<Act>);

/// A close mark that sends `act`, for a message of DukUI's own.
pub(crate) fn close_mark<C>(act: Act) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(CloseKind(Some(act)))), Vec::new(), false)
}

impl ElementKind for CloseKind {
    fn name(&self) -> &'static str {
        "bar_close"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CloseWidget { kind: self.clone(), touch: Touch::default() })
    }
}

struct CloseWidget {
    kind: CloseKind,
    touch: Touch,
}

impl AnyWidget for CloseWidget {
    fn update(&mut self, element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {
        let element: &dyn std::any::Any = element;
        if let Some(kind) = element.downcast_ref::<CloseKind>() {
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        room.fit(Size::new(CROSS + 2.0 * CROSS_ROOM, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let color = if self.touch.hovered { Token::Text } else { Token::Muted };
        paint_cross(painter, cx.bounds().center(), (CROSS / 2.0, 1.5), cx.color(color));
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
            match &self.kind.0 {
                Some(act) => cx.send(act.clone()),
                None => cx.effects.push(Effect::BarClosed),
            }
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(Text::message("dukui-bar-close"));
        node.add_action(Action::Default);
    }
}

/// The window's foot: the bar, if there is one, and the dialogs of DukUI's
/// own, each a surface that takes no room.
#[derive(Clone, Copy)]
pub(crate) struct DockKind;

/// The element of the dock holding `bar`, `question` and the dialogs of a
/// chooser and of the sheet of Print.
pub(crate) fn dock<C>(
    bar: Element<C>,
    question: Element<C>,
    chooser: Element<C>,
    print: Element<C>,
) -> Element<C> {
    let children = vec![bar, question, chooser, print];
    Element::new(Kind::Widget(Rc::new(DockKind)), children, false)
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
        let bar = cx.measure(0, room.loosen().deflate(2.0 * FOOT, FOOT));
        cx.place(0, Point::new(0.0, 0.0), bar);
        let none = Size::new(0.0, 0.0);
        for dialog in 1..cx.len() {
            let size = cx.measure(dialog, Constraints::tight(none));
            cx.place(dialog, Point::new(0.0, 0.0), size);
        }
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
