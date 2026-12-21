// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The attached dialog's own edge (mockup sheet 8, the spec's `.sheet`):
//! windowd draws no frame for an attached modal dialog, so the dialog's
//! content draws a grip at its top, the edge down its sides and along its
//! bottom, with the bottom corners rounded by `corner.menu`, and the
//! shadow the sheet casts into itself under the title bar. In high contrast
//! the edge is two white lines and nothing is shaded.
//!
//! The surface is as large as the content and the window server clips
//! what lies outside it, so the sheet's drop shadow, which the mockup
//! draws below it, has no room (docs/deferred.md).
//!
//! The frame also presses the default button when Enter reaches it from a
//! field or from anything else that does not take Enter itself.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::parts::Press;
use crate::Text;
use crate::access::{self, Role};
use crate::controls::look::two_stops;
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
use crate::style::Scheme;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, KeyPhase, LayoutCx,
    PaintCx, UpdateCx,
};

/// Room from the sheet's top to its content: the grip's margin, the grip
/// and the gap under it.
const TOP: f64 = 15.0;
/// Room beside the content.
const SIDE: f64 = 14.0;
/// Room under the content.
const BOTTOM: f64 = 12.0;
/// The grip's width, height and margin from the top.
const GRIP: (f64, f64, f64) = (34.0, 4.0, 5.0);
/// How far the shade under the title bar reaches.
const SHADE: f64 = 9.0;

/// The frame of an attached dialog's content.
#[derive(Clone)]
pub(crate) struct FrameKind {
    /// What the screen reader calls the dialog: its main instruction.
    pub(crate) name: Option<Text>,
    /// Whether it is a task dialog, which the reader calls an alert dialog.
    pub(crate) task: bool,
    /// What Enter does where nothing else takes it.
    pub(crate) enter: Option<Press>,
    /// The path of the default button from the frame's own children, where
    /// the focus lands when the dialog has no text field.
    pub(crate) default: Option<Vec<usize>>,
}

/// The frame around `content`.
pub(crate) fn framed<C>(kind: FrameKind, content: Element<C>) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(kind)), vec![content], false)
}

impl ElementKind for FrameKind {
    fn name(&self) -> &'static str {
        "dialog_frame"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Frame { kind: self.clone() })
    }
}

/// The widget of the frame.
pub(crate) struct Frame {
    kind: FrameKind,
}

impl Frame {
    /// The path of the default button within the frame's own children.
    pub(crate) fn default_path(&self) -> Option<&[usize]> {
        self.kind.default.as_deref()
    }
}

/// The default button's path under `widget`, if it is a dialog's frame.
pub(crate) fn default_of(widget: &dyn AnyWidget) -> Option<Vec<usize>> {
    let widget: &dyn Any = widget;
    widget.downcast_ref::<Frame>()?.default_path().map(<[usize]>::to_vec)
}

impl AnyWidget for Frame {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<FrameKind>() {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let inner = Constraints::loose(Size::new(
            (room.max.width - 2.0 * SIDE).max(0.0),
            (room.max.height - TOP - BOTTOM).max(0.0),
        ));
        let content = cx.measure(0, inner);
        cx.place(0, Point::new(SIDE, TOP), content);
        room.fit(Size::new(content.width + 2.0 * SIDE, content.height + TOP + BOTTOM))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let radius = cx.token_size("corner.menu");
        // The box reaches above the sheet by its corner, so only the
        // bottom corners show round.
        let tall = Rect::new(
            Point::new(bounds.left(), bounds.top() - radius),
            Size::new(bounds.width(), bounds.height() + radius),
        );
        let high = cx.high_contrast();
        let light = cx.scheme() == Scheme::Light;
        painter.clip(&bounds, |painter| {
            painter.fill(&RoundedRect::new(tall, radius), cx.color(Token::Background));
            if high {
                let edge = RoundedRect::new(tall.inset(1.0), radius);
                painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(2.0));
                return;
            }
            let shade = if light { 0.35 } else { 0.6 };
            let strip = Rect::new(bounds.origin, Size::new(bounds.width(), SHADE));
            let black = Color::rgb8(0, 0, 0);
            painter.fill(&strip, two_stops(&strip, black.with_alpha(shade), black.with_alpha(0.0)));
            let ring = cx.color(Token::Text).with_alpha(if light { 0.08 } else { 0.18 });
            painter.stroke(
                &RoundedRect::new(tall.inset(1.5), radius),
                ring,
                &StrokeStyle::new(1.0),
            );
            let line = cx.color(Token::AreaBorder);
            painter.stroke(
                &RoundedRect::new(tall.inset(0.5), radius),
                line,
                &StrokeStyle::new(1.0),
            );
        });
        let grip = Rect::new(
            Point::new(bounds.center().x - GRIP.0 / 2.0, bounds.top() + GRIP.2),
            Size::new(GRIP.0, GRIP.1),
        );
        painter.fill(&RoundedRect::new(grip, GRIP.1 / 2.0), cx.color(Token::Border));
        cx.paint_children(painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        let enter = key.phase() == KeyPhase::Down && matches!(key.key(), Key::Named(Named::Enter));
        match (&self.kind.enter, enter) {
            (Some(press), true) => {
                press.fire(cx);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(if self.kind.task { Role::AlertDialog } else { Role::Dialog });
        if let Some(name) = &self.kind.name {
            node.set_name(name.clone());
        }
    }
}
