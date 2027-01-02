// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.listed()`: the lines of a choice in a box, each an icon, its words and
//! a few small words at its end. The group (`group`) draws the box and the
//! item the selection under its line; what is in a line and where the lines
//! stand is here.

use dukui_render::geometry::{Point, Size};

use crate::element::{Element, IntoElement};
use crate::icon::decorative;
use crate::layout::{Align, Arrangement, Length, arrange};
use crate::widget::{Constraints, LayoutCx};
use crate::{Text, text};

/// Room between the box and its lines.
const AROUND: f64 = 6.0;

/// Room at the ends of a line, and over and under what it shows.
const BESIDE: f64 = 7.0;
const ABOVE: f64 = 4.0;

/// How large a line's icon is, and the room between the parts of a line.
const ICON: f64 = 18.0;
const GAP: f64 = 12.0;

/// How high a line is at least.
const LEAST: f64 = 28.0;

/// What the line of a choice shows: `icon`, its `label` and what is at its
/// end. The label wraps where the line is too narrow for it.
pub(super) fn content<C>(
    icon: Option<&'static str>,
    label: Text,
    trailing: Option<Text>,
) -> Element<C> {
    let square = Length::Fixed(ICON);
    let icon = icon.map(|name| decorative(name).width(square).height(square).key("icon"));
    let label = text(label).into_element().width(Length::Fill).key("label");
    let trailing = trailing.map(|words| text(words).caption().into_element().key("trailing"));
    let parts = [icon, Some(label), trailing].into_iter().flatten();
    arrange(Arrangement::Row, parts).spacing(GAP).align(Align::Center)
}

/// Places a line's content in the middle of the line, which is as wide as
/// `room`.
pub(super) fn lay_out_line(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    let inner = Size::new((room.max.width - 2.0 * BESIDE).max(0.0), f64::INFINITY);
    let content = cx.measure(0, Constraints::loose(inner));
    let height = (content.height + 2.0 * ABOVE).max(LEAST).round();
    let width =
        if room.max.width.is_finite() { room.max.width } else { content.width + 2.0 * BESIDE };
    cx.place(0, Point::new(BESIDE, ((height - content.height) / 2.0).round()), content);
    room.fit(Size::new(width, height))
}

/// Places the lines under each other, each as wide as the box.
pub(super) fn lay_out_box(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    let wide = if room.max.width.is_finite() {
        (room.max.width - 2.0 * AROUND).max(0.0)
    } else {
        let any = Constraints::loose(Size::new(f64::INFINITY, f64::INFINITY));
        (0..cx.len()).map(|line| cx.measure(line, any).width).fold(0.0, f64::max)
    };
    let mut down = AROUND;
    for line in 0..cx.len() {
        let size = cx.measure(line, Constraints::loose(Size::new(wide, f64::INFINITY)));
        cx.place(line, Point::new(AROUND, down), size);
        down += size.height;
    }
    room.fit(Size::new(wide + 2.0 * AROUND, down + AROUND))
}
