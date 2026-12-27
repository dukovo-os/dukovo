// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `keys_label(shortcut)`: a shortcut drawn as key caps, as help pages,
//! tips and the shortcuts window show them (section 12).
//!
//! The shortcut is written as `#[command(shortcut = ..)]` writes it
//! (`Ctrl+Shift+S`) and is cut by the same reading of 3a's shortcut names
//! the screen reader's use (`look::shortcut_parts`), so a modifier has the
//! platform's name on its cap ("Ctrl", "Shift") and the screen reader says
//! it whole ("Control+Shift+S"). Each cap is a small raised box in the
//! pane color; in high contrast it has a line all round and no shade. A
//! shortcut that names no key is shown as one cap of the text it was given.
//!
//! The letters on the caps are the shortcut's own, in capitals. Drawing
//! them as the person's keyboard layout labels the keys needs a lookup
//! from a shortcut's key to the key of that layout, which DukUI's keymap
//! does not make: it reads the layout only for dead keys
//! (docs/deferred.md).

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::{ShortcutPart, from_start, shortcut_parts};
use crate::Text;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// Room between a cap's edge and its text, across.
const CAP_PADDING: f64 = 5.0;

/// Room above and below a cap's text.
const CAP_HEIGHT_EXTRA: f64 = 3.0;

/// Room between two caps.
const GAP: f64 = 3.0;

/// How thick the lip along a cap's bottom edge is.
const LIP: f64 = 2.0;

/// A shortcut's key caps, as `keys_label(shortcut)` makes them.
#[derive(Clone, Debug, PartialEq)]
pub struct KeysLabel {
    shortcut: String,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Draws `shortcut`, such as `Ctrl+Shift+S`, as key caps.
#[must_use]
#[track_caller]
pub fn keys_label(shortcut: &str) -> KeysLabel {
    // A shortcut is a few words; a longer string is not one.
    KeysLabel { shortcut: shortcut.chars().take(64).collect(), made: MadeAt::here() }
}

impl<C> IntoElement<C> for KeysLabel {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false).made(made)
    }
}

impl ElementKind for KeysLabel {
    fn name(&self) -> &'static str {
        "keys_label"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Caps::new(self.clone()))
    }
}

struct Caps {
    kind: KeysLabel,
    row: CapRow,
    spoken: String,
}

impl Caps {
    fn new(kind: KeysLabel) -> Caps {
        Caps { kind, row: CapRow::default(), spoken: String::new() }
    }

    fn texts(&self) -> (Vec<String>, String) {
        match shortcut_parts(&self.kind.shortcut) {
            Some(parts) => (
                parts.iter().map(|part| part.cap().to_owned()).collect(),
                parts.iter().map(ShortcutPart::spoken).collect::<Vec<_>>().join("+"),
            ),
            None => (vec![self.kind.shortcut.clone()], self.kind.shortcut.clone()),
        }
    }
}

impl AnyWidget for Caps {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<KeysLabel>() else { return };
        if next != &self.kind {
            self.kind = next.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let (caps, spoken) = self.texts();
        self.spoken = spoken;
        self.row = CapRow::lay_out(cx, &caps);
        room.fit(self.row.size())
    }

    fn baseline(&self) -> Option<f64> {
        None
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.row.paint(cx, painter, cx.bounds());
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Label);
        node.set_name(Text::data(&self.spoken));
    }
}

/// Key caps laid out in a row, for the label and for the field that shows
/// keys a person chose.
#[derive(Default)]
pub(crate) struct CapRow {
    caps: Vec<Arc<Laid>>,
    height: f64,
}

impl CapRow {
    /// One cap for each of `words`.
    pub(crate) fn lay_out(cx: &LayoutCx<'_>, words: &[String]) -> CapRow {
        let caps: Vec<Arc<Laid>> =
            words.iter().map(|cap| cx.line(cap, &TextStyle::caption(), None)).collect();
        let height =
            caps.iter().map(|laid| laid.size().height).fold(0.0, f64::max) + CAP_HEIGHT_EXTRA;
        CapRow { caps, height }
    }

    /// The room the row takes.
    pub(crate) fn size(&self) -> Size {
        let widths = self.caps.iter().map(|laid| cap_width(laid, self.height));
        let gaps = GAP * self.caps.len().saturating_sub(1) as f64;
        Size::new(widths.sum::<f64>() + gaps, self.height)
    }

    /// Draws the caps from the start side of `bounds`, as tall as it is.
    pub(crate) fn paint(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let height = bounds.height();
        let radius = cx.token_size("corner.field").min(4.0);
        let mut start = 0.0;
        for laid in &self.caps {
            let width = cap_width(laid, height);
            let left = from_start(bounds, cx.direction(), start, width);
            let cap = Rect::new(Point::new(left, bounds.top()), Size::new(width, height));
            paint_cap(cx, painter, cap, radius);
            let size = laid.size();
            let origin = Point::new(
                cap.left() + ((width - size.width) / 2.0).round(),
                cap.top() + ((height - LIP - size.height) / 2.0).round(),
            );
            laid.paint(painter, origin, cx.color(Token::Text), Antialias::Gray);
            start += width + GAP;
        }
    }
}

/// The raised box of one cap.
fn paint_cap(cx: &PaintCx<'_>, painter: &mut Painter<'_>, cap: Rect, radius: f64) {
    let outline = RoundedRect::new(cap, radius);
    let edge = RoundedRect::new(cap.inset(0.5), radius);
    if cx.high_contrast() {
        painter.fill(&outline, cx.color(Token::Background));
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(1.0));
        return;
    }
    painter.fill(&outline, cx.color(Token::Pane));
    painter.clip(&outline, |painter| {
        let lip =
            Rect::new(Point::new(cap.left(), cap.bottom() - LIP), Size::new(cap.width(), LIP));
        painter.fill(&lip, cx.color(Token::Border));
    });
    painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
}

/// How wide the cap of `laid` is in a row of caps `height` tall: at least
/// square.
fn cap_width(laid: &Laid, height: f64) -> f64 {
    (laid.size().width + 2.0 * CAP_PADDING).max(height)
}
