// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `info_bar(kind, text)`: a message that stays in the page until its
//! cause is gone (section 12 of the design), with the status colors on
//! their soft grounds and the matching icon.
//!
//! The bar takes the room it is given across and as many lines as its text
//! needs beside its one button, `.command(command)`, which is a `button`
//! of its own: it takes the focus, shows the command's state and sends the
//! command as every button does. An error reads as an `Alert` and the
//! other kinds as a `Status` (section 17.8). The screen reader is told the
//! words when the bar appears and when a later view gives it other words
//! or another kind: an error at once, over what the reader is saying, and
//! the other kinds after it.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, Options, TextStyle};
use dukui_tokens::Token;

use crate::Text;
use crate::access::{self, Politeness, Role};
use crate::command::{Commands, Uses};
use crate::controls::button::button;
use crate::controls::look::{at_start, control_height, from_start, paint_icon, text_options};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// Room between the bar's edge and what it holds.
const PADDING: Size = Size::new(10.0, 6.0);

/// Room between the icon, the words and the button.
const GAP: f64 = 8.0;

/// The least width the words get beside the button.
const LEAST_WORDS: f64 = 120.0;

/// How serious the message of an info bar is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InfoKind {
    /// Something to know.
    Info,
    /// Something went as the person wanted.
    Success,
    /// Something needs care soon.
    Warning,
    /// Something failed.
    Error,
}

impl InfoKind {
    fn icon(self) -> &'static str {
        match self {
            InfoKind::Info => "dialog-information",
            InfoKind::Success => "dialog-success",
            InfoKind::Warning => "dialog-warning",
            InfoKind::Error => "dialog-error",
        }
    }

    /// The tokens of the ground and the border.
    fn ground(self) -> (Option<Token>, Option<Token>) {
        match self {
            InfoKind::Info => (Some(Token::Pane), None),
            InfoKind::Success => (Some(Token::OkSoft), Some(Token::Ok)),
            InfoKind::Warning => (Some(Token::WarnSoft), Some(Token::Warn)),
            InfoKind::Error => (Some(Token::BadSoft), Some(Token::Bad)),
        }
    }

    /// An error interrupts the reader; the rest wait their turn.
    fn role(self) -> Role {
        match self {
            InfoKind::Error => Role::Alert,
            InfoKind::Info | InfoKind::Success | InfoKind::Warning => Role::Status,
        }
    }

    /// How soon the reader says the bar's words.
    fn politeness(self) -> Politeness {
        match self {
            InfoKind::Error => Politeness::Assertive,
            InfoKind::Info | InfoKind::Success | InfoKind::Warning => Politeness::Polite,
        }
    }
}

/// An info bar, as `info_bar(kind, text)` makes it.
pub struct InfoBar<C> {
    kind: InfoKind,
    text: Text,
    button: Option<Element<C>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// A bar of the given `kind` that says `text`.
#[track_caller]
pub fn info_bar<C>(kind: InfoKind, text: impl Into<Text>) -> InfoBar<C> {
    InfoBar { kind, text: text.into(), button: None, made: MadeAt::here() }
}

impl<C> InfoBar<C> {
    /// Gives the bar a button that sends `command`, such as Try Again.
    #[must_use]
    pub fn command<G: Commands>(mut self, command: G) -> InfoBar<C>
    where
        C: Uses<G>,
    {
        self.button = Some(button(command).into_element());
        self
    }
}

/// An info bar of DukUI's own, whose `button` is one of its own as well. It
/// is a stop of F6's round, for it stands outside the app's view.
pub(crate) fn own_info_bar<C>(kind: InfoKind, text: Text, button: Element<C>) -> Element<C> {
    let kind = InfoBarKind { kind, text, region: true };
    Element::new(Kind::Widget(Rc::new(kind)), vec![button], false)
}

impl<C> IntoElement<C> for InfoBar<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let kind = InfoBarKind { kind: self.kind, text: self.text, region: false };
        Element::new(Kind::Widget(Rc::new(kind)), self.button.into_iter().collect(), false)
            .made(made)
    }
}

#[derive(Clone)]
struct InfoBarKind {
    kind: InfoKind,
    text: Text,
    /// Whether F6 goes to it.
    region: bool,
}

impl ElementKind for InfoBarKind {
    fn name(&self) -> &'static str {
        "info bar"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        cx.announce_as(self.text.clone(), self.kind.politeness());
        Box::new(InfoBarWidget { kind: self.clone(), laid: None, icon_side: 0.0, words_top: 0.0 })
    }
}

struct InfoBarWidget {
    kind: InfoBarKind,
    laid: Option<Arc<Laid>>,
    /// The side the icon is drawn at, which the control size gives.
    icon_side: f64,
    /// Where the words start from the top of the bar.
    words_top: f64,
}

impl InfoBarWidget {
    fn lay_out_words(&mut self, cx: &LayoutCx<'_>, width: f64) -> Size {
        let words = cx.env().text(&self.kind.text);
        let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
        let scale = cx.scale();
        let style = TextStyle::body();
        let first = cx.shaper().layout(&words, &style, &options, Some(width), scale);
        // The lines are laid out again at their own width: within a wider
        // room a right-to-left line would align at the room's far end,
        // outside the box the words are drawn in.
        let own = (first.size().width * scale).ceil() / scale;
        let laid = cx.shaper().layout(&words, &style, &options, Some(own), scale);
        let size = laid.size();
        self.laid = Some(laid);
        size
    }
}

impl AnyWidget for InfoBarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<InfoBarKind>() else { return };
        if kind.kind != self.kind.kind || kind.text != self.kind.text {
            self.kind = kind.clone();
            cx.announce_as(self.kind.text.clone(), self.kind.kind.politeness());
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 320.0 };
        self.icon_side = cx.icon_size();
        let least = control_height(cx.inherited.tokens, cx.control_size()) + 2.0 * PADDING.height;
        let mut button = Size::default();
        if cx.len() > 0 {
            button = cx.measure(0, Constraints::loose(Size::new(width / 2.0, least)));
        }
        let across = width - 2.0 * PADDING.width - self.icon_side - GAP;
        let beside = if cx.len() > 0 { button.width + GAP } else { 0.0 };
        // A button that would leave the words too little room goes under
        // them.
        let stacked = cx.len() > 0 && across - beside < LEAST_WORDS;
        if stacked {
            // There it has the whole row for its label.
            let row = Size::new((width - 2.0 * PADDING.width).max(0.0), least);
            button = cx.measure(0, Constraints::loose(row));
        }
        let words =
            self.lay_out_words(cx, (if stacked { across } else { across - beside }).max(0.0));
        let height = if stacked {
            words.height + GAP + button.height + 2.0 * PADDING.height
        } else {
            least.max(words.height + 2.0 * PADDING.height)
        };
        self.words_top = if stacked { PADDING.height } else { (height - words.height) / 2.0 };
        if cx.len() > 0 {
            let left = width - PADDING.width - button.width;
            let top = if stacked {
                PADDING.height + words.height + GAP
            } else {
                (height - button.height) / 2.0
            };
            cx.place(0, Point::new(left, top), button);
        }
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let radius = cx.token_size("corner.button");
        let (ground, border) = self.kind.kind.ground();
        if let Some(ground) = ground {
            painter.fill(&RoundedRect::new(bounds, radius), cx.color(ground));
        }
        let line = 1.0 + f64::from(cx.high_contrast());
        let border = border.map_or_else(|| cx.color_named("item.selected.border"), |b| cx.color(b));
        painter.stroke(
            &RoundedRect::new(bounds.inset(line / 2.0), radius),
            border,
            &StrokeStyle::new(line),
        );
        let direction = cx.direction();
        let place = at_start(bounds, direction, PADDING.width, self.icon_side);
        paint_icon(cx, painter, self.kind.kind.icon(), place);
        if let Some(laid) = &self.laid {
            let start = PADDING.width + self.icon_side + GAP;
            let x = from_start(bounds, direction, start, laid.size().width);
            let top = bounds.top() + self.words_top.round();
            laid.paint(painter, Point::new(x, top), cx.color(Token::Text), Antialias::Gray);
        }
        cx.paint_children(painter);
    }

    fn region(&self) -> bool {
        self.kind.region
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(self.kind.kind.role());
        node.set_name(self.kind.text.clone());
    }
}
