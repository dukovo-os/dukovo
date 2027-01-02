// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text_table(titles, rows)`: some rows of words and numbers under their
//! titles, to read and to take along, as the best times of the last days are.
//! The first column has the names, at the start, and as much of the width as
//! the others leave; the others are at their end, where numbers line up. A
//! row is one line. In a room too narrow for that, as with large text, the
//! widest columns give way, and their words wrap.
//!
//! `.as_text()` is the same table with tabs between the cells, which a
//! spreadsheet and a mail read as columns: "Copy as text" copies that.
//!
//! It is for the tens of rows that a page has room for. What a person sorts,
//! chooses rows in, or has thousands of rows of is a
//! [`table`](crate::table), which shows a collection.
//!
//! The whole table is one widget, which lays out a line for each cell. The
//! screen reader finds a row for each row, with a cell for each cell.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, Numerals, TextStyle, Weight};
use dukui_tokens::Token;

use super::look::from_start;
use crate::Text;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format::in_words;
use crate::layout::widest;
use crate::render::Painter;
use crate::style::{Border, Corner, Outline};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The room round the words of a cell, beside them and above and below.
const ROUND: Size = Size::new(11.0, 8.0);

/// How thick the line between two rows is.
const LINE: f64 = 1.0;

/// Rows of words under their titles, as [`text_table`] makes them.
#[derive(Clone, Debug)]
pub struct TextTable {
    /// The titles, and then each row; all have as many cells.
    lines: Vec<Vec<Text>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// The `rows` under the `titles` of their columns.
///
/// ```
/// use dukui::TextTable;
/// use dukui::prelude::*;
///
/// fn days(days: &[(Date, u32)]) -> TextTable {
///     let row = |&(day, wins)| [format::date(day, DateStyle::Medium), format::number(wins)];
///     text_table([Text::verbatim("Day"), Text::verbatim("Wins")], days.iter().map(row))
/// }
/// ```
#[must_use]
#[track_caller]
pub fn text_table<const COLUMNS: usize>(
    titles: [Text; COLUMNS],
    rows: impl IntoIterator<Item = [Text; COLUMNS]>,
) -> TextTable {
    let lines = [titles].into_iter().chain(rows).map(Vec::from).collect();
    TextTable { lines, made: MadeAt::here() }
}

impl TextTable {
    /// The table of `lines`, the first of which has the titles, all of one
    /// length: for a control whose columns its data decides.
    #[track_caller]
    pub(crate) fn of_lines(lines: Vec<Vec<Text>>) -> TextTable {
        TextTable { lines, made: MadeAt::here() }
    }

    /// The titles and the rows in the person's language, a line each, with
    /// a tab between two cells, as a spreadsheet takes them. A tab or an end
    /// of a line in a cell's own words is a space.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// let said = |words: &'static str| Text::verbatim(words);
    /// let table = text_table([said("Day"), said("Wins")], [[said("Monday"), said("3")]]);
    /// assert_eq!(table.as_text(), "Day\tWins\nMonday\t3");
    /// ```
    #[must_use]
    pub fn as_text(&self) -> String {
        let cell = |words: &Text| in_words(words).replace(['\t', '\n', '\r'], " ");
        let line = |cells: &Vec<Text>| cells.iter().map(cell).collect::<Vec<_>>().join("\t");
        self.lines.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

impl<C> IntoElement<C> for TextTable {
    fn into_element(self) -> Element<C> {
        let kind = TableKind { lines: self.lines.into() };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
            .made(self.made)
            .clip(Outline::Rounded(Corner::Balloon))
            .border(Border::Normal)
    }
}

#[derive(Clone)]
struct TableKind {
    lines: Rc<[Vec<Text>]>,
}

impl ElementKind for TableKind {
    fn name(&self) -> &'static str {
        "text table"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TableWidget {
            kind: self.clone(),
            laid: Vec::new(),
            widths: Vec::new(),
            rows: Vec::new(),
            rtl: false,
        })
    }
}

struct TableWidget {
    kind: TableKind,
    /// The words of each cell, line by line.
    laid: Vec<Vec<Arc<Laid>>>,
    /// How wide each column is, and where each row starts and the last ends,
    /// with the line under it.
    widths: Vec<f64>,
    rows: Vec<f64>,
    /// Whether the region reads right to left, as the last layout found it.
    rtl: bool,
}

impl TableWidget {
    /// How wide the columns are in `room`, when their words want `wanted`:
    /// the first has what the others leave. Where there is too little room
    /// for all, the widest give way.
    fn widths(mut wanted: Vec<f64>, room: f64) -> Vec<f64> {
        if !room.is_finite() {
            return wanted;
        }
        let most = widest(&wanted, room);
        wanted.iter_mut().for_each(|width| *width = width.min(most));
        if let Some((first, others)) = wanted.split_first_mut() {
            *first = (room - others.iter().sum::<f64>()).max(0.0);
        }
        wanted
    }

    /// The top of the row at `line` and its height without the line under it.
    fn row(&self, line: usize) -> (f64, f64) {
        (self.rows[line], self.rows[line + 1] - self.rows[line] - LINE)
    }

    /// The place of the cell at `column` of the line at `line`, from the
    /// widget's top left.
    fn cell(&self, line: usize, column: usize) -> Rect {
        let before: f64 = self.widths[..column].iter().sum();
        let width = self.widths[column];
        let left = if self.rtl { self.widths.iter().sum::<f64>() - before - width } else { before };
        let (top, height) = self.row(line);
        Rect::new(Point::new(left, top), Size::new(width, height))
    }
}

impl AnyWidget for TableWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<TableKind>() else { return };
        if kind.lines != self.kind.lines {
            cx.relayout();
            cx.accessibility_changed();
        }
        self.kind = kind.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.rtl = cx.inherited.direction == crate::window_tree::env::Direction::RightToLeft;
        let title = TextStyle::body().weight(Weight::Semibold);
        let cell = TextStyle::body().numerals(Numerals::Tabular);
        let lay = |cx: &LayoutCx<'_>, widths: Option<&[f64]>| -> Vec<Vec<Arc<Laid>>> {
            let words = |(at, line): (usize, &Vec<Text>)| {
                let style = if at == 0 { &title } else { &cell };
                let inside = |column: usize| {
                    widths.map(|widths| (widths[column] - 2.0 * ROUND.width).max(0.0))
                };
                let one = |(column, words): (usize, &Text)| {
                    let words = cx.env().text(words);
                    match inside(column) {
                        Some(width) => cx.lines(&words, style, width),
                        None => cx.line(&words, style, None),
                    }
                };
                line.iter().enumerate().map(one).collect()
            };
            self.kind.lines.iter().enumerate().map(words).collect()
        };
        self.laid = lay(cx, None);
        let columns = self.kind.lines.first().map_or(0, Vec::len);
        let wanted = |column: usize| {
            let widths = self.laid.iter().map(|line| line[column].size().width);
            widths.fold(0.0, f64::max).ceil() + 2.0 * ROUND.width
        };
        let wanted: Vec<f64> = (0..columns).map(wanted).collect();
        self.widths = TableWidget::widths(wanted.clone(), room.max.width);
        let wraps = self.widths.iter().zip(&wanted).any(|(width, wanted)| width < wanted);
        if wraps {
            self.laid = lay(cx, Some(&self.widths));
        }
        let height = |cells: &Vec<Arc<Laid>>| {
            let highest = cells.iter().map(|words| words.size().height).fold(0.0, f64::max);
            highest.ceil() + 2.0 * ROUND.height + LINE
        };
        let mut heights: Vec<f64> = self.laid.iter().map(height).collect();
        if !wraps {
            // Rows of one line each are all as high as the highest.
            let highest = heights.iter().copied().fold(0.0, f64::max);
            heights.fill(highest);
        }
        let mut down = 0.0;
        self.rows = vec![down];
        self.rows.extend(heights.iter().map(|height| {
            down += height;
            down
        }));
        room.fit(Size::new(self.widths.iter().sum(), (down - LINE).max(0.0)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let corner = Vector::new(bounds.left(), bounds.top());
        let (ink, line) = (cx.color(Token::Text), cx.color(Token::Border));
        for (at, cells) in self.laid.iter().enumerate() {
            if at > 0 {
                let top = bounds.top() + self.rows[at] - LINE;
                let place = Point::new(bounds.left(), top);
                painter.fill(&Rect::new(place, Size::new(bounds.width(), LINE)), line);
            }
            for (column, words) in cells.iter().enumerate() {
                let cell = self.cell(at, column);
                let cell = Rect::new(cell.origin + corner, cell.size);
                let size = words.size();
                let from =
                    if column == 0 { ROUND.width } else { cell.width() - ROUND.width - size.width };
                let left = from_start(cell, cx.direction(), from, size.width);
                let top = cell.top() + ((cell.height() - size.height) / 2.0).round();
                words.paint(painter, Point::new(left, top), ink, Antialias::Gray);
            }
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Table);
        let bounds = cx.bounds();
        let placed =
            |rect: Rect| Rect::new(bounds.origin + Vector::new(rect.left(), rect.top()), rect.size);
        for (at, cells) in self.kind.lines.iter().enumerate() {
            let mut row = access::Node::default();
            row.set_role(Role::Row);
            row.set_position(at + 1, self.kind.lines.len());
            for (column, words) in cells.iter().enumerate() {
                let mut cell = access::Node::default();
                cell.set_role(if at == 0 { Role::ColumnHeader } else { Role::Cell });
                cell.set_name(words.clone());
                row.add_part(column as u64, placed(self.cell(at, column)), cell);
            }
            let (top, height) = self.row(at);
            let place = Rect::new(Point::new(0.0, top), Size::new(bounds.width(), height));
            node.add_part(at as u64, placed(place), row);
        }
    }
}
