// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.pill(icon)`: a button with round ends and small words after an icon,
//! one of several ways on from a page. It has the ground of an option, which
//! it shares with the chips that turn on and off, and a line that lights
//! under the pointer.

use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle};

use super::super::look::{
    Face, LookState, at_start, control_height, from_start, option_face, paint_icon,
};
use crate::render::Painter;
use crate::widget::{Constraints, LayoutCx, PaintCx};

/// Room between a pill's end and what it shows, and over and under words
/// that are larger than the pill.
const PADDING: f64 = 13.0;
const ABOVE: f64 = 4.0;

/// A pill's icon, and the room to its words.
const ICON: f64 = 16.0;
const ICON_GAP: f64 = 6.0;

/// What a button that is a pill shows before its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pill {
    /// The name of an icon of the system's set, or no name for none.
    pub(super) icon: &'static str,
}

impl Pill {
    /// The room that the icon takes before the words.
    fn before(self) -> f64 {
        if self.icon.is_empty() { 0.0 } else { ICON + ICON_GAP }
    }

    /// How high a pill is around what is `high`.
    fn height(cx: &LayoutCx<'_>, high: f64) -> f64 {
        let least = control_height(cx.inherited.tokens, cx.control_size()) + 2.0;
        least.max(high + 2.0 * ABOVE).round()
    }

    /// Places the content that stands in the label's place, and says how
    /// large the whole pill is in `room`.
    pub(super) fn lay_out_content(self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let around = 2.0 * PADDING + self.before();
        let inner = Size::new((room.max.width - around).max(0.0), room.max.height);
        let content = cx.measure(0, Constraints::loose(inner));
        let height = Pill::height(cx, content.height);
        let top = ((height - content.height) / 2.0).round();
        cx.place(0, Point::new(PADDING + self.before(), top), content);
        room.fit(Size::new(content.width + around, height))
    }

    /// Lays `label` out, and says how large the whole pill is in `room`.
    pub(super) fn lay_out(
        self,
        cx: &mut LayoutCx<'_>,
        label: &str,
        room: Constraints,
    ) -> (Arc<Laid>, Size) {
        let around = 2.0 * PADDING + self.before();
        let most = room.max.width.is_finite().then(|| (room.max.width - around).max(0.0));
        let laid = cx.line(label, &TextStyle::caption(), most);
        let words = laid.size();
        let height = Pill::height(cx, words.height);
        (laid, room.fit(Size::new(words.width + around, height)))
    }

    pub(super) fn paint(
        self,
        cx: &mut PaintCx<'_>,
        painter: &mut Painter<'_>,
        bounds: Rect,
        face: Face,
        laid: Option<&Laid>,
    ) {
        let hovered = matches!(face, Face::Hover | Face::Pressed);
        let state = LookState { hovered, ..LookState::default() };
        option_face(cx, painter, bounds, state);
        let direction = cx.direction();
        if !self.icon.is_empty() {
            paint_icon(cx, painter, self.icon, at_start(bounds, direction, PADDING, ICON));
        }
        let Some(laid) = laid else {
            cx.paint_children(painter);
            return;
        };
        let size = laid.size();
        let x = from_start(bounds, direction, PADDING + self.before(), size.width);
        let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
        laid.paint(painter, Point::new(x, top), cx.item_ink(state), Antialias::Gray);
    }
}
