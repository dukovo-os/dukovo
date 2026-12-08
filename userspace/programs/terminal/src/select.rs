// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Selecting text with the pointer: which cell the pointer is on, how
//! many times it clicked there, and the selection that makes.
//!
//! One click and a drag select by character, two by word, three by
//! line, and Alt with a drag a block. The selection itself is the
//! screen's (`alacritty_terminal`), which keeps it in place while the
//! text scrolls and says what text it holds: a line's end where a line
//! ended, and none where a line was wrapped.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::term::{Term, viewport_to_point};

use crate::paint::Grid;
use crate::tab::Heard;

/// How long after a click another on the same cell counts with it, in
/// milliseconds.
const AGAIN: u32 = 400;

/// A place of the screen the pointer is on: a cell of the view, and
/// the half of the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// The cell's column.
    pub column: usize,
    /// The cell's row of the view.
    pub row: usize,
    /// The half of the cell: a selection starts and ends between
    /// letters.
    pub side: Side,
}

impl Spot {
    /// The cell.
    pub fn cell(self) -> (usize, usize) {
        (self.column, self.row)
    }
}

/// The spot of a screen `columns` by `lines` that the pixel `at` of
/// the window is on, where `grid` says the screen is. A pixel outside
/// the screen is on the nearest cell's far half.
pub fn spot(grid: &Grid, (columns, lines): (usize, usize), at: (i32, i32)) -> Spot {
    let across = at.0 - grid.at.0;
    let (last_column, last_row) = (columns.saturating_sub(1), lines.saturating_sub(1));
    let (column, side) = if across < 0 {
        (0, Side::Left)
    } else if across >= columns as i32 * grid.cell.width {
        (last_column, Side::Right)
    } else {
        let column = (across / grid.cell.width) as usize;
        let within = across - column as i32 * grid.cell.width;
        (column, if 2 * within < grid.cell.width { Side::Left } else { Side::Right })
    };
    let row = ((at.1 - grid.at.1).div_euclid(grid.cell.height)).clamp(0, last_row as i32) as usize;
    Spot { column, row, side }
}

/// The clicks of the left button, counted.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clicks {
    /// The last click: when, on which cell, and which it was of a row.
    last: Option<(u32, (usize, usize), u8)>,
}

impl Clicks {
    /// A click at the time `time`, in milliseconds, on `cell`: 1 for a
    /// first click, 2 and 3 for those that follow it on the same cell
    /// in time, and 1 again after the third.
    pub fn click(&mut self, time: u32, cell: (usize, usize)) -> u8 {
        let count = match self.last {
            Some((before, same, count))
                if same == cell && time.wrapping_sub(before) <= AGAIN && count < 3 =>
            {
                count + 1
            }
            _ => 1,
        };
        self.last = Some((time, cell, count));
        count
    }
}

/// What a click that is the `count`th of its row selects by, with Alt
/// held or not.
pub fn kind(count: u8, alt: bool) -> SelectionType {
    match (alt, count) {
        (true, _) => SelectionType::Block,
        (false, 1) => SelectionType::Simple,
        (false, 2) => SelectionType::Semantic,
        (false, _) => SelectionType::Lines,
    }
}

/// The place of the screen's text the spot `spot` of its view is.
fn point(screen: &Term<Heard>, spot: Spot) -> Point {
    let back = screen.grid().display_offset();
    let column = Column(spot.column.min(screen.columns().saturating_sub(1)));
    viewport_to_point(back, Point::new(spot.row, column))
}

/// Starts a selection of the kind `kind` at `spot`.
pub fn start(screen: &mut Term<Heard>, kind: SelectionType, spot: Spot) {
    screen.selection = Some(Selection::new(kind, point(screen, spot), spot.side));
}

/// Takes the selection's end to `spot`. Returns whether there is one.
pub fn extend(screen: &mut Term<Heard>, spot: Spot) -> bool {
    let point = point(screen, spot);
    match &mut screen.selection {
        Some(selection) => {
            selection.update(point, spot.side);
            true
        }
        None => false,
    }
}

/// Takes the selection away. Returns whether there was one.
pub fn clear(screen: &mut Term<Heard>) -> bool {
    screen.selection.take().is_some()
}

/// What of the screen's text is selected.
pub fn range(screen: &Term<Heard>) -> Option<SelectionRange> {
    screen.selection.as_ref().and_then(|selection| selection.to_range(screen))
}

/// Takes away a selection that holds nothing, as a click without a
/// move leaves one.
pub fn clear_if_empty(screen: &mut Term<Heard>) {
    if screen.selection.as_ref().is_some_and(Selection::is_empty) {
        screen.selection = None;
    }
}

/// The lines that look different once `before` is selected no more and
/// `after` is: the first of them and the last. A selection that grew
/// or shrank at one end changes only the lines between its two ends
/// there.
pub fn changed(
    before: Option<SelectionRange>,
    after: Option<SelectionRange>,
) -> Option<(Line, Line)> {
    if before == after {
        return None;
    }
    let lines = |range: SelectionRange| (range.start.line, range.end.line);
    let (Some(before), Some(after)) = (before, after) else {
        return before.or(after).map(lines);
    };
    let ends = |one: Point, other: Point| (one.line.min(other.line), one.line.max(other.line));
    if !before.is_block && !after.is_block {
        if before.start == after.start {
            return Some(ends(before.end, after.end));
        }
        if before.end == after.end {
            return Some(ends(before.start, after.start));
        }
    }
    Some((before.start.line.min(after.start.line), before.end.line.max(after.end.line)))
}

/// The text that is selected, if any is.
pub fn text(screen: &Term<Heard>) -> Option<String> {
    screen.selection_to_string().filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::tab::tests::tab;
    use crate::text::Cell;

    const GRID: Grid =
        Grid { at: (12, 46), cell: Cell { width: 8, height: 21, baseline: 15 }, size: 14.0 };

    #[test]
    fn the_pointer_is_on_a_half_of_a_cell_and_never_outside_the_screen() {
        let on = |x, y| spot(&GRID, (80, 24), (x, y));
        assert_eq!(on(12, 46), Spot { column: 0, row: 0, side: Side::Left });
        assert_eq!(on(16, 46), Spot { column: 0, row: 0, side: Side::Right });
        assert_eq!(on(12 + 8 * 3 + 3, 46 + 21 * 2), Spot { column: 3, row: 2, side: Side::Left });
        // Outside: the nearest cell, on the side away from the screen.
        assert_eq!(on(0, 0), Spot { column: 0, row: 0, side: Side::Left });
        assert_eq!(on(5000, 5000), Spot { column: 79, row: 23, side: Side::Right });
    }

    #[test]
    fn clicks_on_one_cell_in_time_count_to_three() {
        let mut clicks = Clicks::default();
        assert_eq!(clicks.click(1000, (2, 1)), 1);
        assert_eq!(clicks.click(1200, (2, 1)), 2);
        assert_eq!(clicks.click(1400, (2, 1)), 3);
        assert_eq!(clicks.click(1600, (2, 1)), 1);
        // Too late, or on another cell: a first click.
        assert_eq!(clicks.click(2100, (2, 1)), 1);
        assert_eq!(clicks.click(2200, (3, 1)), 1);
        assert_eq!(
            (kind(1, false), kind(2, false), kind(3, false), kind(2, true)),
            (
                SelectionType::Simple,
                SelectionType::Semantic,
                SelectionType::Lines,
                SelectionType::Block
            )
        );
    }

    #[test]
    fn what_is_selected_is_copied_with_line_ends_only_where_lines_ended() {
        let (mut tab, mut program) = tab(10, 4);
        // A line that wraps, and a line that ends.
        program.write_all(b"0123456789abc\r\nnext line").unwrap();
        tab.take(&mut [0; 256], true);
        let screen = tab.screen_mut();
        assert_eq!(text(screen), None);
        start(screen, SelectionType::Simple, Spot { column: 8, row: 0, side: Side::Left });
        assert!(extend(screen, Spot { column: 3, row: 2, side: Side::Right }));
        assert_eq!(text(screen).as_deref(), Some("89abc\nnext"));
        // By word, and by line.
        start(screen, SelectionType::Semantic, Spot { column: 6, row: 2, side: Side::Left });
        assert_eq!(text(screen).as_deref(), Some("line"));
        start(screen, SelectionType::Lines, Spot { column: 1, row: 1, side: Side::Left });
        assert_eq!(text(screen).as_deref(), Some("0123456789abc\n"));
        assert!(clear(screen));
        assert!(!clear(screen) && !extend(screen, Spot { column: 0, row: 0, side: Side::Left }));
    }

    #[test]
    fn a_selection_that_grows_at_one_end_changes_the_lines_between_its_ends() {
        let (mut tab, _program) = tab(10, 6);
        let screen = tab.screen_mut();
        let mut selected = |from: (usize, usize), to: (usize, usize)| {
            start(
                screen,
                SelectionType::Simple,
                Spot { column: from.0, row: from.1, side: Side::Left },
            );
            extend(screen, Spot { column: to.0, row: to.1, side: Side::Right });
            range(screen)
        };
        let short = selected((2, 1), (4, 2));
        let long = selected((2, 1), (4, 4));
        let other = selected((2, 0), (4, 4));
        assert_eq!(changed(short, short), None);
        assert_eq!(changed(short, long), Some((Line(2), Line(4))));
        assert_eq!(changed(long, other), Some((Line(0), Line(1))));
        // Both ends moved, or one of the two is none: all their lines.
        assert_eq!(changed(short, other), Some((Line(0), Line(4))));
        assert_eq!(changed(None, long), Some((Line(1), Line(4))));
        assert_eq!(changed(short, None), Some((Line(1), Line(2))));
    }

    #[test]
    fn a_click_that_selected_nothing_leaves_no_selection() {
        let (mut tab, _program) = tab(10, 4);
        let screen = tab.screen_mut();
        start(screen, SelectionType::Simple, Spot { column: 3, row: 1, side: Side::Left });
        clear_if_empty(screen);
        assert!(screen.selection.is_none());
        start(screen, SelectionType::Simple, Spot { column: 3, row: 1, side: Side::Left });
        extend(screen, Spot { column: 5, row: 1, side: Side::Right });
        clear_if_empty(screen);
        assert!(screen.selection.is_some());
    }
}
