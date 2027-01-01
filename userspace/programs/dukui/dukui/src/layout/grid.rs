// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Grids (section 11.5 of the design): `grid(columns)`, children in columns
//! of given lengths a row at a time, with `.span(..)` and `.cell_align(..)`;
//! and `grid_auto(min_cell_width, items)`, as many columns as fit, for a
//! gallery of tiles.
//!
//! A grid places each row's cells in the first free cells from its start,
//! past the cells that a span from a row above covers. A column of its own
//! length is as wide as its widest single cell; columns that fill share what
//! is left. Where the room is too narrow for the columns of their own length,
//! the widest of them give way, and their words wrap. A row is as tall as its
//! tallest cell, and a cell that spans rows lengthens the last of them when
//! it needs more.

use std::any::Any;
use std::rc::Rc;

use crate::IntoElement;
use crate::access;
use crate::element::{Element, ElementKind, Kind, MadeAt};
use crate::layout::{Align, Point, Size, Space};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, Length, PaintCx,
    UpdateCx,
};

/// A grid being described: its columns, and its rows of children.
pub struct Grid<C> {
    columns: Vec<Length>,
    rows: Vec<Vec<Element<C>>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Arranges rows of children in columns that are `columns` long: `grid([Fixed(120.0), Fill])`. Its
/// children come with [`Grid::rows`].
#[track_caller]
pub fn grid<C>(columns: impl IntoIterator<Item = Length>) -> Grid<C> {
    Grid { columns: columns.into_iter().collect(), rows: Vec::new(), made: MadeAt::here() }
}

impl<C> Grid<C> {
    /// Adds `rows`, each a row of children placed from the start of a new
    /// row of the grid.
    #[must_use]
    pub fn rows<R, E>(mut self, rows: impl IntoIterator<Item = R>) -> Grid<C>
    where
        R: IntoIterator<Item = E>,
        E: IntoElement<C>,
    {
        self.rows.extend(
            rows.into_iter().map(|row| row.into_iter().map(IntoElement::into_element).collect()),
        );
        self
    }
}

impl<C> IntoElement<C> for Grid<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let mut starts = Vec::with_capacity(self.rows.len());
        let mut children = Vec::new();
        for row in self.rows {
            starts.push(children.len());
            children.extend(row);
        }
        let kind = GridKind::Columns { columns: self.columns, starts };
        Element::new(Kind::Widget(Rc::new(kind)), children, false).made(made)
    }
}

/// Shows tiles in as many columns of at least `min_cell_width` as fit, each a share of the row, and
/// starts a new row when one is full. Each child of an iterator needs a key, so its widget's state
/// follows it. `.spacing(..)` is the room between columns, `.line_spacing(..)` that between rows.
#[track_caller]
pub fn grid_auto<C, E: IntoElement<C>>(
    min_cell_width: f64,
    items: impl IntoIterator<Item = E>,
) -> Element<C> {
    let children = items.into_iter().map(IntoElement::into_element).collect();
    Element::new(Kind::Widget(Rc::new(GridKind::Auto { min_cell_width })), children, true)
}

/// A grid's node.
#[derive(Clone, Debug, PartialEq)]
enum GridKind {
    /// `grid`: its columns, and where each row of children starts.
    Columns { columns: Vec<Length>, starts: Vec<usize> },
    /// `grid_auto`.
    Auto { min_cell_width: f64 },
}

impl ElementKind for GridKind {
    fn name(&self) -> &'static str {
        match self {
            GridKind::Columns { .. } => "grid",
            GridKind::Auto { .. } => "grid_auto",
        }
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(GridWidget { kind: self.clone() })
    }
}

struct GridWidget {
    kind: GridKind,
}

/// Where a cell is: its first column and row, and how many it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    column: usize,
    row: usize,
    columns: usize,
    rows: usize,
}

/// The cells of `spans`, placed row by row: each group of `starts` from a
/// new row, each child in the first free cells from the row's start. A
/// span is cut to the grid's columns, and to as many rows as the grid has
/// cells, past which its rows would hold nothing else.
fn place_cells(spans: &[(usize, usize)], starts: &[usize], columns: usize) -> Vec<Cell> {
    let mut taken: Vec<Vec<bool>> = Vec::new();
    let mut cells = Vec::with_capacity(spans.len());
    let (mut row, mut column) = (0, 0);
    for (index, &(wide, tall)) in spans.iter().enumerate() {
        if index > 0 && starts.contains(&index) {
            row = taken.len();
            column = 0;
        }
        let wide = wide.clamp(1, columns.max(1));
        let tall = tall.clamp(1, spans.len());
        loop {
            if column + wide > columns {
                row += 1;
                column = 0;
                continue;
            }
            let free = (row..row + tall).all(|r| {
                (column..column + wide).all(|c| taken.get(r).is_none_or(|cells| !cells[c]))
            });
            if free {
                break;
            }
            column += 1;
        }
        while taken.len() < row + tall {
            taken.push(vec![false; columns]);
        }
        for cells in &mut taken[row..row + tall] {
            cells[column..column + wide].fill(true);
        }
        cells.push(Cell { column, row, columns: wide, rows: tall });
        column += wide;
    }
    cells
}

/// The columns' widths for `lengths` in `avail`, with `natural` the widest
/// single cell of each.
fn column_widths(lengths: &[Length], natural: &[f64], avail: f64, gap: f64) -> Vec<f64> {
    let gaps = gap * lengths.len().saturating_sub(1) as f64;
    let mut widths: Vec<f64> = lengths
        .iter()
        .zip(natural)
        .map(|(length, natural)| match length {
            Length::Fixed(px) => *px,
            Length::Shrink | Length::Fill | Length::Share(_) => *natural,
        })
        .collect();
    if avail.is_finite() {
        // Summed as floats: a few columns of `Share(u32::MAX)` pass u32.
        let shares: f64 = lengths.iter().filter_map(|length| length.shares()).map(f64::from).sum();
        let taken: f64 = lengths
            .iter()
            .zip(&widths)
            .filter(|(length, _)| length.shares().is_none())
            .map(|(_, width)| width)
            .sum();
        let over = taken + gaps - avail;
        if over > 0.0 {
            give_way(lengths, &mut widths, over);
        }
        let left = (avail - taken - gaps).max(0.0);
        for (length, width) in lengths.iter().zip(&mut widths) {
            if let Some(share) = length.shares() {
                *width = left * f64::from(share) / shares.max(1.0);
            }
        }
    }
    widths
}

/// Takes `over` from the columns of their own length, the widest first.
fn give_way(lengths: &[Length], widths: &mut [f64], over: f64) {
    let own = |length: &Length| matches!(length, Length::Shrink);
    let natural: Vec<f64> =
        lengths.iter().zip(&*widths).filter(|(length, _)| own(length)).map(|(_, w)| *w).collect();
    let most = widest(&natural, natural.iter().sum::<f64>() - over);
    for (_, width) in lengths.iter().zip(widths).filter(|(length, _)| own(length)) {
        *width = width.min(most);
    }
}

/// How wide the widest of columns that want the widths `wanted` may be, for
/// all of them to stand in `room`: the narrow ones keep what they want.
pub(crate) fn widest(wanted: &[f64], room: f64) -> f64 {
    let mut wanted = wanted.to_vec();
    wanted.sort_by(f64::total_cmp);
    let mut left = room.max(0.0);
    for (at, width) in wanted.iter().enumerate() {
        let share = left / (wanted.len() - at) as f64;
        if *width > share {
            return share;
        }
        left -= width;
    }
    f64::INFINITY
}

/// Where each track starts, with `gap` between them.
fn starts_of(lengths: &[f64], gap: f64) -> Vec<f64> {
    let mut at = 0.0;
    lengths
        .iter()
        .map(|length| {
            let start = at;
            at += length + gap;
            start
        })
        .collect()
}

/// The length of tracks `first..first + count` with the gaps between them.
fn spanned(lengths: &[f64], first: usize, count: usize, gap: f64) -> f64 {
    lengths[first..first + count].iter().sum::<f64>() + gap * (count - 1) as f64
}

/// The widest single cell of each column that takes its content's width,
/// measured in `avail`; zero for the others.
fn natural_widths(
    cx: &mut LayoutCx<'_>,
    cells: &[Cell],
    lengths: &[Length],
    avail: f64,
) -> Vec<f64> {
    let mut natural = vec![0.0_f64; lengths.len()];
    let room = Constraints::loose(Size::new(avail, f64::INFINITY));
    for (index, cell) in cells.iter().enumerate() {
        let shrinks = matches!(lengths[cell.column], Length::Shrink)
            || (!avail.is_finite() && lengths[cell.column].shares().is_some());
        if cell.columns == 1 && shrinks {
            natural[cell.column] = natural[cell.column].max(cx.measure(index, room).width);
        }
    }
    natural
}

/// The first lines of the cells of a grid's row that go by them
/// ([`Align::Baseline`]): how much is above the line they share, and how much
/// below it.
#[derive(Clone, Copy, Default)]
struct FirstLines {
    above: f64,
    below: f64,
}

impl FirstLines {
    /// Takes in a cell `height` high, whose first line is so far `down`.
    fn add(&mut self, down: f64, height: f64) {
        self.above = self.above.max(down);
        self.below = self.below.max(height - down);
    }

    fn height(self) -> f64 {
        self.above + self.below
    }
}

/// Lays a grid of `lengths` out, its rows of children starting at
/// `starts`.
fn lay_out_columns(
    cx: &mut LayoutCx<'_>,
    room: Constraints,
    lengths: &[Length],
    starts: &[usize],
) -> Size {
    let column_gap = cx.spacing(Space::Related);
    let row_gap = cx.line_spacing(Space::Related);
    let lengths: &[Length] = if lengths.is_empty() { &[Length::Fill] } else { lengths };
    let columns = lengths.len();
    let spans: Vec<(usize, usize)> =
        (0..cx.len()).map(|index| cx.child(index).span.unwrap_or((1, 1))).collect();
    let cells = place_cells(&spans, starts, columns);
    let avail = room.max.width;
    let natural = natural_widths(cx, &cells, lengths, avail);
    let widths = column_widths(lengths, &natural, avail, column_gap);

    let rows = cells.iter().map(|cell| cell.row + cell.rows).max().unwrap_or(0);
    let mut heights = vec![0.0_f64; rows];
    let mut lines = vec![FirstLines::default(); rows];
    let mut sizes = Vec::with_capacity(cells.len());
    for (index, cell) in cells.iter().enumerate() {
        let width = spanned(&widths, cell.column, cell.columns, column_gap);
        let low = match cx.child(index).cell_align {
            None | Some(Align::Stretch) => width,
            Some(_) => 0.0,
        };
        let cell_room =
            Constraints { min: Size::new(low, 0.0), max: Size::new(width, f64::INFINITY) };
        let size = cx.measure(index, cell_room);
        let row = cell.row;
        if let Some(down) = first_line(cx, index, *cell) {
            lines[row].add(down, size.height);
            heights[row] = heights[row].max(lines[row].height());
        } else if cell.rows == 1 {
            heights[row] = heights[row].max(size.height);
        }
        sizes.push(size);
    }
    for (cell, size) in cells.iter().zip(&sizes).filter(|(cell, _)| cell.rows > 1) {
        let has = spanned(&heights, cell.row, cell.rows, row_gap);
        heights[cell.row + cell.rows - 1] += (size.height - has).max(0.0);
    }

    let xs = starts_of(&widths, column_gap);
    let ys = starts_of(&heights, row_gap);
    for (index, (cell, size)) in cells.iter().zip(&sizes).enumerate() {
        let width = spanned(&widths, cell.column, cell.columns, column_gap);
        let height = spanned(&heights, cell.row, cell.rows, row_gap);
        let align = cx.child(index).cell_align.unwrap_or(Align::Stretch);
        let down = match first_line(cx, index, *cell) {
            Some(down) => {
                let lines = lines[cell.row];
                Align::Center.offset(height, lines.height()) + lines.above - down
            }
            None => Align::Center.offset(height, size.height),
        };
        let across = xs[cell.column] + align.offset(width, size.width);
        cx.place(index, Point::new(across, ys[cell.row] + down), *size);
    }
    let width = widths.iter().sum::<f64>() + column_gap * (columns - 1) as f64;
    let height = heights.iter().sum::<f64>() + row_gap * rows.saturating_sub(1) as f64;
    room.grow(Size::new(width, height))
}

/// How far down the first line of the cell of child `index` is, if the cell
/// goes by that and has one.
fn first_line(cx: &LayoutCx<'_>, index: usize, cell: Cell) -> Option<f64> {
    let goes_by_it = cell.rows == 1 && cx.child(index).cell_align == Some(Align::Baseline);
    goes_by_it.then(|| cx.child_baseline(index)).flatten()
}

/// Lays `grid_auto`'s tiles out in columns at least `least` wide.
fn lay_out_auto(cx: &mut LayoutCx<'_>, room: Constraints, least: f64) -> Size {
    let gap = cx.spacing(Space::Related);
    let row_gap = cx.line_spacing(Space::Related);
    let count = cx.len();
    let least = least.max(1.0);
    let avail = room.max.width;
    let (columns, width) = if avail.is_finite() {
        let columns = (((avail + gap) / (least + gap)).floor() as usize).max(1);
        (columns, ((avail - gap * (columns - 1) as f64) / columns as f64).max(0.0))
    } else {
        (count.max(1), least)
    };
    let cell_room = Constraints::width(width);
    let sizes: Vec<Size> = (0..count).map(|index| cx.measure(index, cell_room)).collect();
    let mut down = 0.0;
    for (row, chunk) in sizes.chunks(columns).enumerate() {
        if row > 0 {
            down += row_gap;
        }
        let height = chunk.iter().map(|size| size.height).fold(0.0, f64::max);
        for (column, size) in chunk.iter().enumerate() {
            let along = column as f64 * (width + gap);
            cx.place(row * columns + column, Point::new(along, down), *size);
        }
        down += height;
    }
    let used = columns.min(count.max(1));
    let across = if avail.is_finite() { avail } else { used as f64 * (width + gap) - gap };
    room.grow(Size::new(across, down))
}

impl AnyWidget for GridWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<GridKind>()
            && *kind != self.kind
        {
            self.kind = kind.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        match &self.kind {
            GridKind::Columns { columns, starts } => lay_out_columns(cx, room, columns, starts),
            GridKind::Auto { min_cell_width } => lay_out_auto(cx, room, *min_cell_width),
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_side_by_side(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[cfg(test)]
mod tests {
    use super::{Cell, column_widths, place_cells};
    use crate::widget::Length;

    #[test]
    fn spans_skip_the_cells_a_row_above_covers() {
        // Two columns: a cell two rows tall, then three single cells.
        let cells = place_cells(&[(1, 2), (1, 1), (1, 1), (1, 1)], &[0], 2);
        let places: Vec<(usize, usize)> =
            cells.iter().map(|cell| (cell.row, cell.column)).collect();
        assert_eq!(places, [(0, 0), (0, 1), (1, 1), (2, 0)]);
    }

    #[test]
    fn each_row_of_children_starts_a_row_of_the_grid() {
        let cells = place_cells(&[(1, 1), (1, 1), (1, 1)], &[0, 1], 3);
        assert_eq!(cells[1], Cell { column: 0, row: 1, columns: 1, rows: 1 });
        assert_eq!(cells[2], Cell { column: 1, row: 1, columns: 1, rows: 1 });
    }

    #[test]
    fn a_span_wider_than_the_grid_takes_the_whole_row() {
        let cells = place_cells(&[(1, 1), (5, 1)], &[0], 3);
        assert_eq!(cells[1], Cell { column: 0, row: 1, columns: 3, rows: 1 });
    }

    #[test]
    fn a_span_taller_than_the_grid_s_cells_is_cut_to_them() {
        let cells = place_cells(&[(1, usize::MAX), (1, 1)], &[0], 2);
        assert_eq!(cells[0], Cell { column: 0, row: 0, columns: 1, rows: 2 });
        assert_eq!(cells[1], Cell { column: 1, row: 0, columns: 1, rows: 1 });
    }

    #[test]
    fn the_largest_shares_split_the_width_without_passing_u32() {
        let lengths = [Length::Share(u32::MAX), Length::Share(u32::MAX), Length::Fixed(10.0)];
        let widths = column_widths(&lengths, &[0.0; 3], 210.0, 0.0);
        assert_eq!(widths, [100.0, 100.0, 10.0]);
    }

    #[test]
    fn fixed_columns_keep_their_width_and_filling_ones_share_the_rest() {
        let lengths = [Length::Fixed(120.0), Length::Fill, Length::Share(2), Length::Shrink];
        let widths = column_widths(&lengths, &[0.0, 0.0, 0.0, 40.0], 400.0, 10.0);
        assert_eq!(widths, [120.0, 70.0, 140.0, 40.0]);
    }

    #[test]
    fn the_widest_columns_of_their_own_length_give_way_where_the_room_is_too_narrow() {
        let lengths = [Length::Shrink, Length::Fixed(60.0), Length::Shrink, Length::Shrink];
        let natural = [150.0, 0.0, 30.0, 90.0];
        let widths = |avail| column_widths(&lengths, &natural, avail, 10.0);
        assert_eq!(widths(360.0), [150.0, 60.0, 30.0, 90.0]);
        assert_eq!(widths(330.0), [120.0, 60.0, 30.0, 90.0]);
        assert_eq!(widths(240.0), [60.0, 60.0, 30.0, 60.0]);
        assert_eq!(widths(150.0), [20.0, 60.0, 20.0, 20.0]);
        assert_eq!(widths(50.0), [0.0, 60.0, 0.0, 0.0]);
    }
}
