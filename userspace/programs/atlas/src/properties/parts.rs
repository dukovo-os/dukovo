// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages are made of: rows of a name and what it is, the line
//! between groups of them, and words that are pressed as a link.

use dukui::access::Node;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::Token;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};

use super::PropertiesCommand;
use crate::look::{Face, press};

/// The narrowest the column of the names is, in points.
const LABEL: f64 = 104.0;

/// One row of [`facts`].
pub(super) enum Row {
    /// A name and what it is.
    Fact(Text, Element<PropertiesCommand>),
    /// The line between two groups.
    Line,
    /// Something across both columns.
    Across(Element<PropertiesCommand>),
}

/// A row with `value` as plain words.
pub(super) fn fact(label: Text, value: impl Into<Text>) -> Row {
    Row::Fact(label, text(value).into_element())
}

/// The rows under each other, their names in one column.
pub(super) fn facts(rows: impl IntoIterator<Item = Row>) -> Element<PropertiesCommand> {
    let cells = rows.into_iter().map(|row| match row {
        Row::Fact(label, value) => {
            let label = text(label).caption().min_width(LABEL);
            vec![label, value.width(Length::Fill)]
        }
        Row::Line => vec![line().span(2, 1)],
        Row::Across(element) => vec![element.span(2, 1)],
    });
    grid([Length::Shrink, Length::Fill])
        .rows(cells)
        .into_element()
        .spacing(10.0)
        .line_spacing(5.0)
        .width(Length::Fill)
}

/// The words of `content`, which the screen reader calls `name` and which send
/// `command` when pressed.
pub(super) fn pressed(
    name: Text,
    command: PropertiesCommand,
    content: impl IntoElement<PropertiesCommand>,
) -> Element<PropertiesCommand> {
    press(Face::Step, name, command).holds(content)
}

/// Words that are pressed as a link.
pub(super) fn link(words: Text, command: PropertiesCommand) -> Element<PropertiesCommand> {
    pressed(words.clone(), command, text(words).link())
}

/// The line between two groups.
pub(super) fn line() -> Element<PropertiesCommand> {
    <Line as Widget<PropertiesCommand>>::element_with(4, [])
}

/// `rows` in one frame, with a line between them.
pub(super) fn framed(
    rows: impl IntoIterator<Item = Element<PropertiesCommand>>,
) -> Element<PropertiesCommand> {
    let mut all = Vec::new();
    for (at, row) in rows.into_iter().enumerate() {
        if at > 0 {
            all.push(<Line as Widget<PropertiesCommand>>::element_with(0, []));
        }
        all.push(row);
    }
    boxed(col(all).spacing(0.0).width(Length::Fill))
}

/// `list` in the same frame.
pub(super) fn boxed(list: Element<PropertiesCommand>) -> Element<PropertiesCommand> {
    <Frame as Widget<PropertiesCommand>>::element_with((), [list])
}

/// A thin line across its room, with so many points above it and under it.
struct Line(u8);

impl<C: Commands> Widget<C> for Line {
    type Element = u8;

    fn build(around: &u8, _cx: &mut BuildCx<'_>) -> Self {
        Line(*around)
    }

    fn update(&mut self, around: &u8, cx: &mut UpdateCx<'_>) {
        if self.0 != *around {
            self.0 = *around;
            cx.relayout();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        room.fit(Size::new(width, 1.0 + 2.0 * f64::from(self.0)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let across = Rect::new(
            Point::new(bounds.left(), bounds.top() + f64::from(self.0)),
            Size::new(bounds.width(), 1.0),
        );
        painter.fill(&across, cx.color(Token::Border));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// The edge and the ground of a list.
struct Frame;

impl<C: Commands> Widget<C> for Frame {
    type Element = ();

    fn build(_element: &(), _cx: &mut BuildCx<'_>) -> Self {
        Frame
    }

    fn update(&mut self, _element: &(), _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let less = |size: Size| Size::new((size.width - 2.0).max(0.0), size.height);
        let inner = cx.layout_child(0, Constraints { min: less(room.min), max: less(room.max) });
        cx.place_child(0, Point::new(1.0, 1.0));
        room.fit(Size::new(inner.width + 2.0, inner.height + 2.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&RoundedRect::new(bounds, 3.0), cx.color(Token::Pane));
        let edge = RoundedRect::new(bounds.inset(0.5), 2.5);
        painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
