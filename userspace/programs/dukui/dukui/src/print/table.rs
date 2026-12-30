// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `print::Table`: rows that go on from page to page, with the headers over
//! each.
//!
//! The columns share the page's width by what is in them: each is as wide
//! as its widest cell where there is room for all, and otherwise the wide
//! ones give way and their words wrap. The first rows stand for the others
//! there ([`SAMPLE`]), so the widths of a long table are known at once. No
//! column is narrower than [`NARROWEST`]: a table with more of them than fit
//! side by side is drawn smaller as a whole.
//!
//! A row stays on one page. One that is higher than a page is cut between
//! its lines, which all have one height.

use std::cell::{Ref, RefCell};
use std::ops::Range;

use dukui_render::geometry::{Point, Rect, Size, Transform};
use dukui_render::paper::Tag;
use dukui_text::{Options, TextAlign, TextStyle, Weight};
use dukui_tokens::Token;

use super::PrintJob;
use super::paper::{PageText, Paper};
use super::view::SMALLEST;
use crate::par::prelude::*;
use crate::render::Painter;
use crate::text::Text as Words;

/// The size of the words, in points.
const SIZE: f32 = 10.0;

/// The space over and under the words of a row, and beside a cell's.
const OVER: f64 = 4.0;
const BESIDE: f64 = 6.0;

/// How many rows the widths of the columns are found by.
const SAMPLE: usize = 256;

/// The narrowest a column gets, in points.
const NARROWEST: f64 = 36.0;

/// How many rows at least are laid out together to find where pages end, and
/// how many of them by one thread at a time.
const BLOCK: usize = 256;
const PIECE: usize = 32;

/// The width of the line under a row, and of the one under the headers.
const LINE: f64 = 0.5;
const HEADER_LINE: f64 = 1.0;

/// Prints a table's contents, its rows flowing from page to page with the
/// headers over each, and the number of each page at its foot. A column of
/// numbers is set at its end, as a table on the screen sets it. A table with
/// more columns than fit side by side is drawn smaller as a whole.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::{pdf, print};
///
/// let headers = ["Month".to_owned(), "Rain".to_owned()];
/// let rows = [["May".to_owned(), "61 mm".to_owned()], ["June".to_owned(), "48 mm".to_owned()]];
/// let job = print::Table::new(headers, rows).name(Text::data("Rain"));
/// assert!(pdf::write(&job, &Paper::LETTER)?.starts_with(b"%PDF"));
/// # Ok::<(), pdf::Error>(())
/// ```
#[derive(Debug)]
pub struct Table {
    headers: Vec<Words>,
    rows: Vec<Vec<Words>>,
    name: Words,
    laid: RefCell<Laid>,
}

/// How the table lies on one paper.
#[derive(Debug, Default)]
struct Laid {
    room: [u64; 3],
    columns: Vec<Column>,
    /// How large the table is drawn, so that its columns fit the page.
    shrunk: f64,
    /// The height of the headers with the line under them.
    header: f64,
    /// Where each page known so far begins, and whether they are all.
    starts: Vec<Start>,
    all: bool,
}

impl Laid {
    /// The printable area of `paper` in the table's own points, of which
    /// there are more across and down where the table is drawn smaller.
    fn area(&self, paper: &Paper) -> Rect {
        let area = paper.printable();
        let (width, height) = (area.width() / self.shrunk, area.height() / self.shrunk);
        Rect::new(area.origin, Size::new(width, height))
    }
}

/// A column's place across the printable area, from where reading starts.
#[derive(Clone, Copy, Debug)]
struct Column {
    from: f64,
    width: f64,
    /// It holds numbers, which are set at its end.
    numbers: bool,
}

/// Where a page begins: a row, and the first of its lines there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Start {
    row: usize,
    line: usize,
}

/// A row's cells, laid out in their columns.
struct Row {
    cells: Vec<PageText>,
    lines: usize,
}

fn style() -> TextStyle {
    TextStyle::body().size(SIZE)
}

fn header_style() -> TextStyle {
    style().weight(Weight::Semibold)
}

fn line_height() -> f64 {
    f64::from(style().line_height())
}

/// The height of a row of `lines` lines, with the line under it.
fn height(lines: usize) -> f64 {
    lines as f64 * line_height() + 2.0 * OVER + LINE
}

impl Table {
    /// A table of `rows` under `headers`, each cell a [`Text`](crate::Text)
    /// or a `String` of the person's data. A row with fewer cells than there
    /// are headers ends in empty ones, and cells past the last header are
    /// left out.
    #[must_use]
    pub fn new<H, R>(
        headers: impl IntoIterator<Item = H>,
        rows: impl IntoIterator<Item = R>,
    ) -> Table
    where
        H: Into<Words>,
        R: IntoIterator,
        R::Item: Into<Words>,
    {
        let cells = |row: R| row.into_iter().map(Into::into).collect();
        Table {
            headers: headers.into_iter().map(Into::into).collect(),
            rows: rows.into_iter().map(cells).collect(),
            name: Words::data(""),
            laid: RefCell::default(),
        }
    }

    /// The name the PDF has as its title, in place of the window's title.
    #[must_use]
    pub fn name(mut self, name: impl Into<Words>) -> Table {
        self.name = name.into();
        self
    }

    /// The table on `paper`, its pages known up to `page` at least.
    fn laid(&self, page: usize, paper: &Paper) -> Ref<'_, Laid> {
        let mut kept = self.laid.borrow_mut();
        if kept.room != paper.room() || kept.starts.is_empty() {
            *kept = self.columns(paper);
        }
        while !kept.all && kept.starts.len() <= page.saturating_add(1) {
            self.next_pages(&mut kept, paper);
        }
        drop(kept);
        self.laid.borrow()
    }

    /// The columns of the table on `paper`, and its first page.
    fn columns(&self, paper: &Paper) -> Laid {
        let room = paper.printable().width();
        let plain = |text: &str, style: &TextStyle| {
            paper.layout_text(text, style, None).width().ceil() + 2.0 * BESIDE
        };
        let sample = &self.rows[..self.rows.len().min(SAMPLE)];
        let mut widths = Vec::new();
        let mut numbers = Vec::new();
        for (index, header) in self.headers.iter().enumerate() {
            let cells: Vec<String> = sample
                .iter()
                .filter_map(|row| row.get(index))
                .map(|cell| paper.words(cell))
                .collect();
            let widest = cells
                .iter()
                .map(|cell| plain(cell, &style()))
                .fold(plain(&paper.words(header), &header_style()), f64::max);
            widths.push(widest);
            numbers.push(are_numbers(&cells));
        }
        let widths = shared_out(&widths, room);
        let wide: f64 = widths.iter().sum();
        // The sum of widths that fill the room may miss it by a rounding.
        let shrunk = if wide > room + 0.01 { (room / wide).max(SMALLEST) } else { 1.0 };
        let mut from = 0.0;
        let columns: Vec<Column> = widths
            .into_iter()
            .zip(numbers)
            .map(|(width, numbers)| {
                let column = Column { from, width, numbers };
                from += width;
                column
            })
            .collect();
        let headers = row(&self.headers, &columns, &header_style(), paper);
        let header = height(headers.lines) - LINE + HEADER_LINE;
        let starts = vec![Start { row: 0, line: 0 }];
        Laid { room: paper.room(), columns, shrunk, header, starts, all: self.rows.is_empty() }
    }

    /// How many lines each of `count` rows from `from` on has.
    fn lines(&self, (from, count): (usize, usize), laid: &Laid, paper: &Paper) -> Vec<usize> {
        let block = &self.rows[from..self.rows.len().min(from + count)];
        // Words are put in the person's language on this thread, which has
        // the translations.
        let words: Vec<Vec<String>> = block
            .iter()
            .map(|cells| cells.iter().map(|cell| paper.words(cell)).collect())
            .collect();
        let lines: Vec<Vec<usize>> = words
            .par_chunks(PIECE)
            .map(|piece| {
                let paper = paper.beside();
                let count = |cells: &Vec<String>| set(cells, &laid.columns, &style(), &paper).lines;
                piece.iter().map(count).collect()
            })
            .collect();
        lines.into_iter().flatten().collect()
    }

    /// Finds where the pages after the last one known begin, through one
    /// block of rows.
    fn next_pages(&self, laid: &mut Laid, paper: &Paper) {
        let page_height = laid.area(paper).height() - laid.header;
        let most = (((page_height - height(0)) / line_height()) as usize).max(1);
        let Some(mut at) = laid.starts.last().copied() else { return };
        let from = at.row;
        let mut left = page_height;
        // More rows than any page has, so that one ends among them.
        let count = BLOCK.max(2 * most);
        for lines in self.lines((from, count), laid, paper) {
            let mut rest = lines - at.line.min(lines);
            // A row higher than a page fills pages of its own.
            while rest > most {
                if left < page_height {
                    laid.starts.push(at);
                }
                at.line += most;
                rest -= most;
                laid.starts.push(at);
                left = page_height;
            }
            if height(rest) > left && left < page_height {
                laid.starts.push(at);
                left = page_height;
            }
            left -= height(rest);
            at = Start { row: at.row + 1, line: 0 };
        }
        // The next block begins with the page that was not filled.
        laid.all = at.row >= self.rows.len();
    }

    /// Draws `lines` of `row` with its top at `top`.
    fn draw_row(
        painter: &mut Painter<'_>,
        row: &Row,
        (laid, paper, top): (&Laid, &Paper, f64),
        lines: Range<usize>,
        cell: impl Fn(usize) -> (Tag, Option<u64>),
    ) {
        let area = laid.area(paper);
        for (index, (text, column)) in row.cells.iter().zip(&laid.columns).enumerate() {
            let from = if paper.right_to_left() {
                area.right() - column.from - column.width
            } else {
                area.left() + column.from
            };
            let shown = lines.start.min(text.line_count())..lines.end.min(text.line_count());
            let (tag, key) = cell(index);
            painter.tagged(tag, key, |painter| {
                let at = Point::new(from + BESIDE, top + OVER);
                text.draw_lines(painter, shown, at, paper.ink(Token::Text));
            });
        }
    }
}

/// `cells` laid out in `columns`.
fn row(cells: &[Words], columns: &[Column], style: &TextStyle, paper: &Paper) -> Row {
    let words: Vec<String> = cells.iter().map(|cell| paper.words(cell)).collect();
    set(&words, columns, style, paper)
}

/// The words of a row laid out in `columns`.
fn set(words: &[String], columns: &[Column], style: &TextStyle, paper: &Paper) -> Row {
    let kit = paper.kit();
    let cells: Vec<PageText> = columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let options = Options {
                align: if column.numbers { TextAlign::End } else { TextAlign::Start },
                direction: kit.direction(),
                language: kit.language(),
                ..Options::default()
            };
            let text = words.get(index).map_or("", String::as_str);
            paper.lay_out(text, style, &options, Some(column.width - 2.0 * BESIDE))
        })
        .collect();
    let lines = cells.iter().map(PageText::line_count).max().unwrap_or(1).max(1);
    Row { cells, lines }
}

/// Whether `cells` hold numbers and nothing but: digits behind a sign or a
/// currency's symbol, and at most a unit of a few letters after them.
fn are_numbers(cells: &[String]) -> bool {
    let number = |cell: &str| {
        let cell = cell.trim_start_matches(|c: char| !c.is_alphanumeric());
        cell.starts_with(char::is_numeric)
            && cell.chars().filter(|c| c.is_alphabetic()).count() <= 3
            && !cell.contains(['/', ':'])
    };
    let mut filled = cells.iter().filter(|cell| !cell.trim().is_empty()).peekable();
    filled.peek().is_some() && filled.all(|cell| number(cell))
}

/// The widths of columns that want `wanted`, together as wide as `room`:
/// what is left over goes to all of them alike, and what is missing is taken
/// from the widest.
fn shared_out(wanted: &[f64], room: f64) -> Vec<f64> {
    let count = wanted.len().max(1) as f64;
    let sum: f64 = wanted.iter().sum();
    if sum <= room {
        return wanted.iter().map(|width| width + (room - sum) / count).collect();
    }
    // The widest that a column may be, found by giving the narrow ones what
    // they want first.
    let mut order: Vec<f64> = wanted.to_vec();
    order.sort_by(f64::total_cmp);
    let (mut left, mut columns) = (room, count);
    for width in order {
        if width > left / columns {
            break;
        }
        left -= width;
        columns -= 1.0;
    }
    let most = (left / columns.max(1.0)).max(NARROWEST);
    wanted.iter().map(|width| width.min(most)).collect()
}

impl PrintJob for Table {
    fn name(&self) -> Words {
        self.name.clone()
    }

    fn pages(&self, paper: &Paper) -> usize {
        self.laid(usize::MAX, paper).starts.len()
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        let laid = self.laid(page, paper);
        let Some(start) = laid.starts.get(page).copied() else { return };
        let end = laid.starts.get(page + 1).copied();
        let end = end.unwrap_or(Start { row: self.rows.len(), line: 0 });
        let area = laid.area(paper);
        let corner = area.origin - Point::new(0.0, 0.0);
        let onto = Transform::translate(-corner)
            .then(&Transform::scale(laid.shrunk))
            .then(&Transform::translate(corner));
        let rule = |painter: &mut Painter<'_>, bottom: f64, width: f64, token| {
            let corner = Point::new(area.left(), bottom - width);
            painter.tagged(Tag::Artifact, None, |painter| {
                painter.fill(&Rect::new(corner, Size::new(area.width(), width)), paper.ink(token));
            });
        };
        let table = |painter: &mut Painter<'_>| {
            let headers = row(&self.headers, &laid.columns, &header_style(), paper);
            // The headers are read once, and only seen again on later pages.
            let (whole, cell) = if page == paper.first_page() {
                (Tag::Row, Tag::ColumnHeader)
            } else {
                (Tag::Artifact, Tag::Artifact)
            };
            painter.tagged(whole, None, |painter| {
                let place = (&*laid, paper, area.top());
                Table::draw_row(painter, &headers, place, 0..headers.lines, |_| {
                    (cell.clone(), None)
                });
            });
            let mut top = area.top() + laid.header;
            rule(painter, top, HEADER_LINE, Token::Muted);
            for number in start.row..self.rows.len().min(end.row + usize::from(end.line > 0)) {
                let row = row(&self.rows[number], &laid.columns, &style(), paper);
                let from = if number == start.row { start.line } else { 0 };
                let to = if number == end.row { end.line } else { row.lines };
                let columns = self.headers.len() as u64 + 1;
                let key = number as u64 * columns + 1;
                painter.tagged(Tag::Row, Some(key), |painter| {
                    Table::draw_row(painter, &row, (&*laid, paper, top), from..to, |index| {
                        (Tag::Cell, Some(key + 1 + index as u64))
                    });
                });
                top += height(to - from);
                rule(painter, top, LINE, Token::Border);
            }
        };
        painter.transform(onto, |painter| painter.tagged(Tag::Table, Some(0), table));
    }

    fn numbered(&self) -> bool {
        true
    }

    fn shrinks_to(&self, paper: &Paper) -> f64 {
        self.laid(0, paper).shrunk
    }
}

#[cfg(test)]
mod tests {
    use dukui_pdf::read::Pdf;

    use super::*;
    use crate::print::{Next, Printing};

    #[test]
    fn narrow_columns_keep_their_width_and_wide_ones_share_the_rest() {
        assert_eq!(shared_out(&[50.0, 100.0], 200.0), [75.0, 125.0]);
        assert_eq!(shared_out(&[50.0, 400.0, 300.0], 350.0), [50.0, 150.0, 150.0]);
    }

    #[test]
    fn a_table_with_more_columns_than_fit_is_made_smaller_and_says_so() {
        let headers = (1..=20).map(|column| format!("Column {column}"));
        let table = Table::new(headers, [(1..=20).map(|cell| format!("{cell}00"))]);
        let paper = Paper::LETTER.supplied();
        let share = table.shrinks_to(&paper);
        assert!((share - 468.0 / (20.0 * NARROWEST)).abs() < 0.001, "{share}");
        let printing = Printing::whole(paper);
        let sheet = printing.picture(1.0, |painter| printing.preview(&table, &[0], painter));
        let width = usize::from(sheet.width());
        let in_the_margin = sheet
            .drawn_pixels()
            .chunks(4 * width)
            .flat_map(|line| line[4 * (width - 71)..].iter())
            .any(|part| *part != 255);
        assert!(!in_the_margin, "a column is past the printable area");
    }

    #[test]
    fn the_headers_are_read_on_the_first_page_that_is_written() {
        let rows = (0..200).map(|row| [format!("Order {row}")]);
        let table = Table::new(["Name".to_owned()], rows);
        let pages = Some(std::iter::once(2..=3).collect());
        let printing = Printing { pages, ..Printing::whole(Paper::LETTER.supplied()) };
        let file = printing.write(&table, String::new(), |_, _| Next::Sheet);
        let tree = Pdf::read(&file.expect("it is written").expect("it is whole")).tree();
        assert_eq!(tree.matches("TH").count(), 1, "{tree}");
    }

    #[test]
    fn a_column_is_of_numbers_when_every_cell_is_one() {
        let are = |cells: &[&str]| {
            are_numbers(&cells.iter().map(ToString::to_string).collect::<Vec<_>>())
        };
        assert!(are(&["61 mm", "1,204.50 €", "", "-3 %"]));
        assert!(!are(&["12", "none"]));
        assert!(!are(&["12/24/2026"]));
        assert!(!are(&["INV-12"]));
        assert!(!are(&["", ""]));
    }
}
