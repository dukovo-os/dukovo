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

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, Options, TextStyle, Weight};
use dukui_tokens::Token;

use crate::Text;
use crate::access::{self, Politeness, Role};
use crate::command::{Commands, Uses};
use crate::controls::button::button;
use crate::controls::look::{at_start, control_height, from_start, paint_icon, text_options};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::layout::{Align, Arrangement, Space, arrange};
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

/// The room at the edges of a strip, and between its words and its buttons.
const STRIP_PADDING: Size = Size::new(12.0, 7.0);
const STRIP_GAP: f64 = 10.0;

/// The width of the line at a strip's start, which has the color of its
/// kind, and how much of the accent color is in the ground of one that is
/// nothing to worry about.
const STRIP_EDGE: f64 = 3.0;
const STRIP_TINT: f32 = 0.12;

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
    buttons: Vec<Element<C>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// A bar of the given `kind` that says `text`.
#[track_caller]
pub fn info_bar<C>(kind: InfoKind, text: impl Into<Text>) -> InfoBar<C> {
    InfoBar { kind, text: text.into(), buttons: Vec::new(), made: MadeAt::here() }
}

impl<C> InfoBar<C> {
    /// Gives the bar a button that sends `command`, such as Try Again. A
    /// second one stands after the first.
    #[must_use]
    pub fn command<G: Commands>(mut self, command: G) -> InfoBar<C>
    where
        C: Uses<G>,
    {
        self.buttons.push(button(command).into_element());
        self
    }
}

/// An info bar of DukUI's own, whose `button` is one of its own as well. It
/// is a stop of F6's round, for it stands outside the app's view.
pub(crate) fn own_info_bar<C>(kind: InfoKind, text: Text, button: Element<C>) -> Element<C> {
    let kind = InfoBarKind { kind, lead: None, text, region: true, strip: false };
    Element::new(Kind::Widget(Rc::new(kind)), vec![button], false)
}

/// A strip across a window, from edge to edge under its command bar, that
/// says `lead`, in bold, then `text`, with `buttons` at its end: what an app
/// must say of the document in the window.
pub(crate) fn strip<C>(
    kind: InfoKind,
    lead: Option<Text>,
    text: Text,
    buttons: Vec<Element<C>>,
) -> Element<C> {
    let kind = InfoBarKind { kind, lead, text, region: true, strip: true };
    let buttons = (!buttons.is_empty())
        .then(|| arrange(Arrangement::Wrap, buttons).spacing(STRIP_GAP).align(Align::Center));
    Element::new(Kind::Widget(Rc::new(kind)), buttons.into_iter().collect(), false)
}

impl<C> IntoElement<C> for InfoBar<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let (kind, text) = (self.kind, self.text);
        let kind = InfoBarKind { kind, lead: None, text, region: false, strip: false };
        let mut buttons = self.buttons;
        if buttons.len() > 1 {
            // They wrap where the bar is narrow.
            let together = arrange(Arrangement::Wrap, buttons).spacing(Space::Related);
            buttons = vec![together];
        }
        Element::new(Kind::Widget(Rc::new(kind)), buttons, false).made(made)
    }
}

#[derive(Clone, PartialEq)]
struct InfoBarKind {
    kind: InfoKind,
    /// What it says first, in bold.
    lead: Option<Text>,
    text: Text,
    /// Whether F6 goes to it.
    region: bool,
    /// Whether it goes from edge to edge, with a line at its start in place
    /// of the icon and the border.
    strip: bool,
}

impl InfoBarKind {
    fn says(&self) -> Text {
        match &self.lead {
            Some(lead) => Text::message("dukui-bar-lead-and-rest")
                .arg("lead", lead.clone())
                .arg("rest", self.text.clone()),
            None => self.text.clone(),
        }
    }

    /// The room at its edges, and between what it holds.
    fn room(&self) -> (Size, f64) {
        if self.strip { (STRIP_PADDING, STRIP_GAP) } else { (PADDING, GAP) }
    }
}

impl ElementKind for InfoBarKind {
    fn name(&self) -> &'static str {
        "info bar"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        cx.announce_as(self.says(), self.kind.politeness());
        Box::new(InfoBarWidget { kind: self.clone(), laid: None, icon_side: 0.0, words_top: 0.0 })
    }
}

struct InfoBarWidget {
    kind: InfoBarKind,
    laid: Option<Arc<Laid>>,
    /// The side the icon is drawn at, which the control size gives: 0 for a
    /// strip, which has none.
    icon_side: f64,
    /// Where the words start from the top of the bar.
    words_top: f64,
}

impl InfoBarWidget {
    fn lay_out_words(&mut self, cx: &LayoutCx<'_>, width: f64) -> Size {
        let words = cx.env().text(&self.kind.says());
        let mut options = text_options(cx.env(), cx.inherited.direction, &Options::default());
        if let Some(lead) = &self.kind.lead {
            let lead = cx.env().text(lead);
            if let Some(at) = words.find(&*lead) {
                options.weights.push((at..at + lead.len(), Weight::Bold));
            }
        }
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

    /// Where the words start from the start of the bar.
    fn words_start(&self) -> f64 {
        let (padding, gap) = self.kind.room();
        padding.width + if self.kind.strip { 0.0 } else { self.icon_side + gap }
    }

    fn paint_words(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let bounds = cx.bounds();
        let x = from_start(bounds, cx.direction(), self.words_start(), laid.size().width);
        let top = bounds.top() + self.words_top.round();
        laid.paint(painter, Point::new(x, top), cx.color(Token::Text), Antialias::Gray);
    }

    /// The ground of a strip, the line under it and the one at its start.
    fn paint_strip(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let (ground, edge) = match self.kind.kind.ground() {
            (Some(ground), Some(edge)) => (cx.color(ground), cx.color(edge)),
            _ => {
                let accent = cx.color(Token::Accent);
                (accent.with_alpha(STRIP_TINT), accent)
            }
        };
        painter.fill(&RoundedRect::new(bounds, 0.0), ground);
        let line = 1.0 + f64::from(cx.high_contrast());
        let under = Rect::new(
            Point::new(bounds.left(), bounds.bottom() - line),
            Size::new(bounds.width(), line),
        );
        painter.fill(&RoundedRect::new(under, 0.0), cx.color(Token::Border));
        let left = from_start(bounds, cx.direction(), 0.0, STRIP_EDGE);
        let start =
            Rect::new(Point::new(left, bounds.top()), Size::new(STRIP_EDGE, bounds.height()));
        painter.fill(&RoundedRect::new(start, 0.0), edge);
    }
}

impl AnyWidget for InfoBarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<InfoBarKind>() else { return };
        if *kind != self.kind {
            self.kind = kind.clone();
            cx.announce_as(self.kind.says(), self.kind.kind.politeness());
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 320.0 };
        let (padding, gap) = self.kind.room();
        self.icon_side = if self.kind.strip { 0.0 } else { cx.icon_size() };
        let start = self.words_start();
        let control = control_height(cx.inherited.tokens, cx.control_size());
        // A strip with nothing to press is as high as its words.
        let least = if self.kind.strip { 0.0 } else { control + 2.0 * padding.height };
        let mut button = Size::default();
        if cx.len() > 0 {
            let row = Size::new((width - 2.0 * padding.width).max(0.0), room.max.height);
            button = cx.measure(0, Constraints::loose(row));
        }
        let across = width - padding.width - start;
        let beside = if cx.len() > 0 { button.width + gap } else { 0.0 };
        // Buttons that take half of the bar, or leave the words too little
        // room, go under them.
        let stacked = cx.len() > 0 && (button.width > width / 2.0 || across - beside < LEAST_WORDS);
        let words =
            self.lay_out_words(cx, (if stacked { across } else { across - beside }).max(0.0));
        let height = if stacked {
            words.height + gap + button.height + 2.0 * padding.height
        } else {
            least.max(words.height.max(button.height) + 2.0 * padding.height)
        };
        self.words_top = if stacked { padding.height } else { (height - words.height) / 2.0 };
        if cx.len() > 0 {
            let left = width - padding.width - button.width;
            let top = if stacked {
                padding.height + words.height + gap
            } else {
                (height - button.height) / 2.0
            };
            cx.place(0, Point::new(left, top), button);
        }
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.kind.strip {
            self.paint_strip(cx, painter);
            self.paint_words(cx, painter);
            return cx.paint_children(painter);
        }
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
        self.paint_words(cx, painter);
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
        node.set_name(self.kind.says());
    }
}
