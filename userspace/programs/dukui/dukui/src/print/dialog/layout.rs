// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the parts of the sheet of Print stand: the strip of pages, the page
//! and the choices side by side, or, where the window has no room for that
//! or the text is large, the choices alone, as wide as any other dialog. The
//! view describes both, since it cannot know the room, and the one that fits
//! is placed.

use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::Direction;
use dukui_tokens::Token;

use crate::access;
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Length, scroll};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The sheet's size, where the window has the room, in logical pixels.
const WHOLE: Size = Size::new(980.0, 610.0);

/// The least room the whole sheet takes; a smaller one has the choices
/// alone.
const LEAST: Size = Size::new(820.0, 380.0);

/// How wide the strip and the choices are beside the page, and the choices
/// alone.
const STRIP: f64 = 104.0;
const CHOICES: f64 = 316.0;
const ALONE: f64 = 412.0;

/// What is left free around the choices and the buttons.
const AROUND: f64 = 16.0;

/// What the sheet consists of.
pub(super) struct Parts<C> {
    pub(super) strip: Element<C>,
    pub(super) page: Element<C>,
    /// The choices as they stand beside the page.
    pub(super) choices: Element<C>,
    /// The choices as they stand alone.
    pub(super) small_choices: Element<C>,
    pub(super) buttons: Element<C>,
}

/// The parts' places among the widget's children, which is the order Tab
/// goes in.
const THE_STRIP: usize = 0;
const THE_PAGE: usize = 1;
const THE_CHOICES: usize = 2;
const THE_SMALL_CHOICES: usize = 3;
const THE_BUTTONS: usize = 4;

impl Parts<()> {
    /// The path of the first button from the dialog's frame.
    pub(super) fn path_of_first_button() -> Vec<usize> {
        vec![0, THE_BUTTONS, 0]
    }
}

/// The element of the sheet's `parts`.
pub(super) fn standing<C>(parts: Parts<C>) -> Element<C> {
    let scrolled =
        |choices: Element<C>| scroll(choices.padding(AROUND)).into_element().width(Length::Fill);
    let children = vec![
        parts.strip,
        parts.page,
        scrolled(parts.choices),
        scrolled(parts.small_choices),
        parts.buttons,
    ];
    Element::new(Kind::Widget(Rc::new(StandingKind)), children, false)
}

#[derive(Clone, Copy)]
struct StandingKind;

impl ElementKind for StandingKind {
    fn name(&self) -> &'static str {
        "print_sheet"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Standing { whole: false })
    }
}

struct Standing {
    /// Whether the page shows beside the choices.
    whole: bool,
}

/// `width` exactly and up to `height`.
fn wide(width: f64, height: f64) -> Constraints {
    Constraints { min: Size::new(width, 0.0), max: Size::new(width, height.max(0.0)) }
}

impl Standing {
    /// The strip, the page and the choices side by side in `size`.
    fn lay_out_whole(cx: &mut LayoutCx<'_>, size: Size) {
        let page = (size.width - STRIP - CHOICES).max(0.0);
        cx.measure(THE_STRIP, Constraints::tight(Size::new(STRIP, size.height)));
        cx.place(THE_STRIP, Point::new(0.0, 0.0), Size::new(STRIP, size.height));
        cx.measure(THE_PAGE, Constraints::tight(Size::new(page, size.height)));
        cx.place(THE_PAGE, Point::new(STRIP, 0.0), Size::new(page, size.height));
        Standing::lay_out_choices(cx, THE_CHOICES, STRIP + page, CHOICES, size.height);
    }

    /// The choices, the child `choices`, over the buttons in a column of
    /// `width` from `left`, no higher than `most`. Returns how high the
    /// column is.
    fn lay_out_choices(
        cx: &mut LayoutCx<'_>,
        choices: usize,
        left: f64,
        width: f64,
        most: f64,
    ) -> f64 {
        let inner = (width - 2.0 * AROUND).max(0.0);
        let buttons = cx.measure(THE_BUTTONS, wide(inner, most - 2.0 * AROUND));
        let foot = buttons.height + AROUND;
        let shown = cx.measure(choices, wide(width, most - foot));
        cx.place(choices, Point::new(left, 0.0), shown);
        // Beside the page the buttons stand at the sheet's foot.
        let height = if choices == THE_CHOICES { most } else { shown.height + foot };
        let top = height - AROUND - buttons.height;
        cx.place(THE_BUTTONS, Point::new(left + AROUND, top), buttons);
        height
    }
}

impl AnyWidget for Standing {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.whole = room.max.width >= LEAST.width && room.max.height >= LEAST.height;
        if self.whole {
            let size =
                Size::new(room.max.width.min(WHOLE.width), room.max.height.min(WHOLE.height));
            Standing::lay_out_whole(cx, size);
            return room.fit(size);
        }
        let width = room.max.width.min(ALONE);
        let height = Standing::lay_out_choices(cx, THE_SMALL_CHOICES, 0.0, width, room.max.height);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.whole {
            let bounds = cx.bounds();
            let mirrored = cx.direction() == Direction::RightToLeft;
            let from_start = |start: f64, width: f64| {
                let left =
                    if mirrored { bounds.right() - start - width } else { bounds.left() + start };
                Rect::new(Point::new(left, bounds.top()), Size::new(width, bounds.height()))
            };
            let page = bounds.width() - STRIP - CHOICES;
            painter.fill(&from_start(0.0, STRIP), cx.color(Token::Pane));
            painter.fill(&from_start(STRIP, page), cx.color(Token::Sunken));
            for edge in [STRIP - 1.0, STRIP + page] {
                painter.fill(&from_start(edge, 1.0), cx.color(Token::AreaBorder));
            }
        }
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// A fill of the room there is, as [`rule`] and [`blank`] are.
#[derive(Clone, Copy, PartialEq)]
enum FillKind {
    /// A line in the color of an area's edge.
    Rule,
    /// Paper with nothing on it.
    Paper,
}

/// A line across, above what the sheet says of the file.
pub(super) fn rule<C>() -> Element<C> {
    let line = Element::new(Kind::Widget(Rc::new(FillKind::Rule)), Vec::new(), false);
    line.width(Length::Fill).height(Length::Fixed(1.0))
}

/// The paper of a page that is not drawn yet.
pub(super) fn blank<C>() -> Element<C> {
    Element::new(Kind::Widget(Rc::new(FillKind::Paper)), Vec::new(), false)
}

impl ElementKind for FillKind {
    fn name(&self) -> &'static str {
        "print_fill"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Filled(*self))
    }
}

struct Filled(FillKind);

impl AnyWidget for Filled {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(0.0, 0.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let color = match self.0 {
            FillKind::Rule => cx.color(Token::AreaBorder),
            FillKind::Paper => Color::rgb8(255, 255, 255),
        };
        painter.fill(&cx.bounds(), color);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
