// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Zooming out of a list to its sections (section 13.1): `.sections_zoom()`
//! shows only the headers, as a grid, and picking one zooms back in at
//! its section.
//!
//! Zoom Out is Ctrl+Minus. A pinch waits for Phase 26's gestures, which
//! will call [`ListWidget::zoom_out`] and [`ListWidget::zoom_in`] as the
//! key does. While the list is zoomed out its children are the headers of
//! every section, each in a grid cell, and the rows are not placed, so
//! the reader reads the headings alone, and the rows' scroll layer is
//! gone from the render thread until the list zooms in.

use dukui_platform::{Key, Named};

use crate::layout::{Point, Rect, Size};
use crate::render::{Painter, StrokeStyle};
use crate::widget::{
    Constraints, Event, EventCx, Handled, KeyPhase, LayoutCx, PaintCx, PointerButton, PointerPhase,
    ScrollDelta,
};
use crate::window_tree::env::Direction;

use super::super::entries::Entry;
use super::super::widget::ListWidget;

/// The room around a header in its cell, in logical pixels.
const CELL_PADDING: f64 = 8.0;

/// The narrowest a cell is, so a grid of short names has columns a
/// pointer can aim at.
const LEAST_CELL_WIDTH: f64 = 72.0;

/// How tall the grid is taken to be before the first layout.
const FIRST_GRID: f64 = 400.0;

/// What a list keeps of its zoomed-out state.
#[derive(Default)]
pub(crate) struct Zoom {
    /// Whether the list shows its sections as a grid.
    pub(crate) out: bool,
    /// The section the keyboard is on.
    cursor: usize,
    /// How far the grid is scrolled.
    offset: f64,
    /// The grid as the last layout made it: how many cells make a row,
    /// how big each is, and how far the grid scrolls.
    columns: usize,
    cell: Size,
    limit: f64,
}

impl Zoom {
    /// How wide the grid is: its columns of cells.
    fn width(&self) -> f64 {
        self.columns as f64 * self.cell.width
    }

    /// Where the cell of `section` is, in the list's own place, with the
    /// grid scrolled. Text running right to left starts the first column
    /// at the right.
    fn cell_rect(&self, section: usize, direction: Direction) -> Rect {
        let (column, row) = (section % self.columns.max(1), section / self.columns.max(1));
        let left = match direction {
            Direction::LeftToRight => column as f64 * self.cell.width,
            Direction::RightToLeft => self.width() - (column + 1) as f64 * self.cell.width,
        };
        Rect::new(Point::new(left, row as f64 * self.cell.height - self.offset), self.cell)
    }

    /// The section whose cell `at` is in, if any of `sections` is.
    fn section_at(&self, at: Point, sections: usize, direction: Direction) -> Option<usize> {
        let from_start = match direction {
            Direction::LeftToRight => at.x,
            Direction::RightToLeft => self.width() - at.x,
        };
        if self.cell.width <= 0.0 || self.cell.height <= 0.0 || from_start < 0.0 {
            return None;
        }
        let column = (from_start / self.cell.width).floor() as usize;
        let row = ((at.y + self.offset) / self.cell.height).floor();
        if column >= self.columns || row < 0.0 {
            return None;
        }
        let section = row as usize * self.columns + column;
        (section < sections).then_some(section)
    }
}

impl ListWidget {
    /// Whether the list zooms out to its sections, as the person has
    /// asked and the list allows.
    fn can_zoom(&self) -> bool {
        self.source.sections_zoom() && self.entries.sections() > 0
    }

    /// Whether Zoom Out would show the sections now: the list zooms, it
    /// has sections, and it is not zoomed out already.
    pub(crate) fn zooms_out(&self) -> bool {
        self.can_zoom() && !self.index.zoom.out
    }

    /// Zooms out to the sections, with the keyboard on the one in view.
    pub(crate) fn zoom_out(&mut self, cx: &mut EventCx<'_>) -> Handled {
        if !self.can_zoom() {
            return Handled::No;
        }
        let top = self.entries.entry(self.entries.at(self.offset.max(0.0)));
        self.index.zoom.cursor = match top {
            Entry::Header(section) => section,
            Entry::Item(item) => self.entries.section_of(item).unwrap_or(0),
        };
        self.index.zoom.out = true;
        self.index.zoom.offset = 0.0;
        self.changed_zoom(cx);
        Handled::Yes
    }

    /// Keeps the zoomed-out state true to the sections the list has now:
    /// the keyboard's cell is one of them, and a list with none, or one
    /// that no longer zooms, shows its rows.
    pub(crate) fn settle_zoom(&mut self) {
        if !self.index.zoom.out {
            return;
        }
        let sections = self.entries.sections();
        let zoom = &mut self.index.zoom;
        zoom.cursor = zoom.cursor.min(sections.saturating_sub(1));
        if sections == 0 || !self.source.sections_zoom() {
            zoom.out = false;
            self.restate = true;
            self.coasting.resend();
        }
    }

    /// The reader's focus while zoomed out: the header of the section the
    /// keyboard is on.
    pub(crate) fn zoomed_focus(&self) -> Vec<usize> {
        self.child_of(Entry::Header(self.index.zoom.cursor)).into_iter().collect()
    }

    /// Zooms back in, at the header of `section` when there is one: the
    /// rows are where they were when the list zoomed out, else.
    pub(crate) fn zoom_in(&mut self, cx: &mut EventCx<'_>, section: Option<usize>) {
        self.index.zoom.out = false;
        if let Some(section) = section {
            self.scroll_to_section(section);
        }
        self.changed_zoom(cx);
    }

    /// The list shows rows or sections now: the host describes them, and
    /// the render thread's scroll is told where it is.
    fn changed_zoom(&mut self, cx: &mut EventCx<'_>) {
        // The scroll layer is made again when the list zooms in, at the
        // top, so the scroll is sent to it again.
        self.coasting.resend();
        self.restate = true;
        cx.relayout();
    }

    /// The headers of every section, which the grid shows.
    pub(crate) fn zoomed_wanted(&self) -> Vec<Entry> {
        (0..self.entries.sections()).map(Entry::Header).collect()
    }

    /// Lays the headers out as a grid of equal cells, in as many columns as
    /// the width holds, and leaves the rows unplaced.
    pub(crate) fn layout_zoomed(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { room.min.width };
        let height = if room.max.height.is_finite() { room.max.height } else { FIRST_GRID };
        let headers: Vec<(usize, usize)> = (0..self.shown.len().min(cx.len()))
            .filter_map(|child| match self.shown[child] {
                Entry::Header(section) => Some((child, section)),
                Entry::Item(_) => None,
            })
            .collect();
        let loose = Constraints::loose(Size::new(width, f64::INFINITY));
        let sizes: Vec<Size> = headers.iter().map(|(child, _)| cx.measure(*child, loose)).collect();
        let widest = sizes.iter().map(|size| size.width).fold(0.0, f64::max);
        let tallest = sizes.iter().map(|size| size.height).fold(0.0, f64::max);
        let columns =
            ((width / (widest + 2.0 * CELL_PADDING).max(LEAST_CELL_WIDTH)).floor() as usize).max(1);
        let cell = Size::new(width / columns as f64, tallest + 2.0 * CELL_PADDING);
        let rows = self.entries.sections().div_ceil(columns);
        let zoom = &mut self.index.zoom;
        zoom.columns = columns;
        zoom.cell = cell;
        zoom.limit = (rows as f64 * cell.height - height).max(0.0);
        zoom.offset = zoom.offset.clamp(0.0, zoom.limit);
        for ((child, section), size) in headers.iter().zip(&sizes) {
            // The pass mirrors the places of a right-to-left list itself.
            let rect = zoom.cell_rect(*section, Direction::LeftToRight);
            let origin = Point::new(
                rect.left() + (cell.width - size.width) / 2.0,
                rect.top() + (cell.height - size.height) / 2.0,
            );
            cx.place(*child, origin, *size);
        }
        if headers.len() != self.entries.sections() {
            self.restate = true;
        }
        self.viewport = Size::new(width, height);
        self.viewport
    }

    /// Draws the headers, and a ring around the one the keyboard is on.
    pub(crate) fn paint_zoomed(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.fill(&cx.bounds(), cx.color(dukui_tokens::Token::Background));
        for child in 0..cx.len() {
            cx.paint_child(child, painter);
        }
        if cx.ringed() {
            let cell = self.index.zoom.cell_rect(self.index.zoom.cursor, cx.direction());
            let origin = cx.bounds().origin;
            let ring =
                Rect::new(Point::new(origin.x + cell.left(), origin.y + cell.top()), cell.size);
            painter.stroke(&ring.inset(1.0), cx.color_named("focus"), &StrokeStyle::new(2.0));
        }
    }

    /// Does what the person's input asks of the grid of sections.
    pub(crate) fn zoomed_event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Primary) =>
            {
                let sections = self.entries.sections();
                let direction = cx.direction();
                match self.index.zoom.section_at(pointer.position(), sections, direction) {
                    Some(section) => {
                        self.zoom_in(cx, Some(section));
                        Handled::Yes
                    }
                    None => Handled::No,
                }
            }
            Event::Scroll(scroll) => self.scroll_grid(cx, scroll),
            Event::Key(key) if key.phase() != KeyPhase::Up => self.zoomed_key(cx, key),
            _ => Handled::No,
        }
    }

    /// Scrolls the grid by `scroll`, when it is taller than the view.
    fn scroll_grid(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        let zoom = &mut self.index.zoom;
        let moved = (zoom.offset + scroll.delta().y).clamp(0.0, zoom.limit);
        if moved == zoom.offset {
            return Handled::No;
        }
        zoom.offset = moved;
        cx.relayout();
        Handled::Yes
    }

    /// Moves the keyboard among the cells, picks one, or zooms back in.
    fn zoomed_key(&mut self, cx: &mut EventCx<'_>, key: &crate::widget::KeyEvent) -> Handled {
        let sections = self.entries.sections();
        if sections == 0 {
            self.zoom_in(cx, None);
            return Handled::Yes;
        }
        let columns = self.index.zoom.columns.max(1);
        let at = self.index.zoom.cursor.min(sections - 1);
        let (before, after) = match cx.direction() {
            Direction::LeftToRight => (Named::Left, Named::Right),
            Direction::RightToLeft => (Named::Right, Named::Left),
        };
        let to = match key.key() {
            Key::Named(name) if *name == before => at.saturating_sub(1),
            Key::Named(name) if *name == after => (at + 1).min(sections - 1),
            Key::Named(Named::Up) => at.saturating_sub(columns),
            Key::Named(Named::Down) => (at + columns).min(sections - 1),
            Key::Named(Named::Home) => 0,
            Key::Named(Named::End) => sections - 1,
            Key::Named(Named::Enter | Named::Space) => {
                self.zoom_in(cx, Some(at));
                return Handled::Yes;
            }
            Key::Named(Named::Escape) => {
                self.zoom_in(cx, None);
                return Handled::Yes;
            }
            Key::Character(letter) if key.modifiers().control && letter == "-" => {
                return Handled::Yes;
            }
            Key::Character(letter)
                if key.modifiers().control && (letter == "=" || letter == "+") =>
            {
                self.zoom_in(cx, Some(at));
                return Handled::Yes;
            }
            _ => return Handled::No,
        };
        self.index.zoom.cursor = to;
        self.keep_cell_in_view(to);
        cx.relayout();
        Handled::Yes
    }

    /// Scrolls the grid so the cell of `section` shows.
    fn keep_cell_in_view(&mut self, section: usize) {
        let height = self.viewport.height;
        let zoom = &mut self.index.zoom;
        let cell = zoom.cell_rect(section, Direction::LeftToRight);
        if cell.top() < 0.0 {
            zoom.offset += cell.top();
        } else if cell.bottom() > height {
            zoom.offset += cell.bottom() - height;
        }
        zoom.offset = zoom.offset.clamp(0.0, zoom.limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(columns: usize, offset: f64) -> Zoom {
        Zoom { out: true, cursor: 0, offset, columns, cell: Size::new(100.0, 40.0), limit: 400.0 }
    }

    #[test]
    fn cells_run_along_a_row_and_then_down_a_row() {
        let zoom = grid(3, 0.0);
        let at = |zoom: &Zoom, section| zoom.cell_rect(section, Direction::LeftToRight).origin;
        assert_eq!(at(&zoom, 0), Point::new(0.0, 0.0));
        assert_eq!(at(&zoom, 2), Point::new(200.0, 0.0));
        assert_eq!(at(&zoom, 3), Point::new(0.0, 40.0));
        assert_eq!(at(&grid(3, 30.0), 3), Point::new(0.0, 10.0), "a scrolled grid");
    }

    #[test]
    fn a_point_is_in_the_cell_under_it_and_a_point_past_the_last_cell_is_in_none() {
        let zoom = grid(3, 0.0);
        assert_eq!(zoom.section_at(Point::new(5.0, 5.0), 7, Direction::LeftToRight), Some(0));
        assert_eq!(zoom.section_at(Point::new(150.0, 45.0), 7, Direction::LeftToRight), Some(4));
        assert_eq!(zoom.section_at(Point::new(5.0, 85.0), 7, Direction::LeftToRight), Some(6));
        assert_eq!(
            zoom.section_at(Point::new(150.0, 85.0), 7, Direction::LeftToRight),
            None,
            "past the last section"
        );
        assert_eq!(
            zoom.section_at(Point::new(305.0, 5.0), 7, Direction::LeftToRight),
            None,
            "past the last column"
        );
        assert_eq!(zoom.section_at(Point::new(5.0, 45.0), 7, Direction::LeftToRight), Some(3));
        assert_eq!(
            grid(3, 40.0).section_at(Point::new(5.0, 5.0), 7, Direction::LeftToRight),
            Some(3),
            "scrolled"
        );
    }

    #[test]
    fn right_to_left_cells_start_at_the_right_and_a_point_is_in_the_mirrored_cell() {
        let zoom = grid(3, 0.0);
        let to_left = Direction::RightToLeft;
        assert_eq!(zoom.cell_rect(0, to_left).origin, Point::new(200.0, 0.0));
        assert_eq!(zoom.cell_rect(2, to_left).origin, Point::new(0.0, 0.0));
        assert_eq!(zoom.cell_rect(3, to_left).origin, Point::new(200.0, 40.0));
        assert_eq!(zoom.section_at(Point::new(295.0, 5.0), 7, to_left), Some(0));
        assert_eq!(zoom.section_at(Point::new(5.0, 5.0), 7, to_left), Some(2));
        assert_eq!(zoom.section_at(Point::new(305.0, 5.0), 7, to_left), None, "past the start");
    }
}
