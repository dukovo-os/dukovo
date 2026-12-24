// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages are made of: rows of a name and what it is, the line
//! between groups of them, and words that are pressed as a link.

use dukui::access::Node;
use dukui::layout::{Point, Rect, Size};
use dukui::prelude::*;
use dukui::render::Painter;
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
            let label = text(label).caption().style(dukui::TextStyle::body()).min_width(LABEL);
            vec![label, value.width(Length::Fill)]
        }
        Row::Line => vec![line().span(2, 1)],
        Row::Across(element) => vec![element.span(2, 1)],
    });
    grid([Length::Shrink, Length::Fill])
        .rows(cells)
        .into_element()
        .spacing(10.0)
        .line_spacing(7.0)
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
    <Line as Widget<PropertiesCommand>>::element_with((), [])
}

/// A thin line across its room.
struct Line;

/// The room above the line and under it, in points.
const AROUND: f64 = 3.0;

impl<C: Commands> Widget<C> for Line {
    type Element = ();

    fn build(_element: &(), _cx: &mut BuildCx<'_>) -> Self {
        Line
    }

    fn update(&mut self, _element: &(), _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        room.fit(Size::new(width, 1.0 + 2.0 * AROUND))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let across = Rect::new(
            Point::new(bounds.left(), bounds.top() + AROUND),
            Size::new(bounds.width(), 1.0),
        );
        painter.fill(&across, cx.color(Token::Border));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
