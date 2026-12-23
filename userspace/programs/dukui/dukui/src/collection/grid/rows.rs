// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the items of a grid list are in its rows.
//!
//! A grid list's items run in rows of so many cells, a section's last row
//! holding what is left, and a section never shares a row with the next.
//! The list works on the rows, so the grid maps each cell to its item and
//! an item to its row and cell. Each section is one [`Block`], so a
//! hundred thousand items cost as little to lay out again, when the grid
//! grows wider, as ten.

use super::GridFlow;

/// The rows of a grid list.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Rows {
    /// How many cells a full row holds.
    cells: usize,
    flow: GridFlow,
    /// Those with items, in order.
    blocks: Vec<Block>,
}

/// The rows of one section, or of every item of a grid without sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    /// The first item, and how many there are.
    item: usize,
    items: usize,
    /// The first row, and how many there are.
    row: usize,
    rows: usize,
}

impl Rows {
    /// The rows of `items` items in rows of `cells`, at least one, grouped
    /// by the sections `sections` counts, if there are any.
    pub(super) fn new(
        cells: usize,
        flow: GridFlow,
        items: usize,
        sections: Option<&[usize]>,
    ) -> Rows {
        let cells = cells.max(1);
        let whole = [items];
        let (mut item, mut row) = (0, 0);
        let mut blocks = Vec::new();
        for items in sections.unwrap_or(&whole).iter().copied() {
            let rows = items.div_ceil(cells);
            if items > 0 {
                blocks.push(Block { item, items, row, rows });
            }
            item += items;
            row += rows;
        }
        Rows { cells, flow, blocks }
    }

    /// How many cells a full row holds.
    pub(super) fn cells(&self) -> usize {
        self.cells
    }

    pub(super) fn flow(&self) -> GridFlow {
        self.flow
    }

    /// How many rows there are.
    pub(super) fn len(&self) -> usize {
        self.blocks.last().map_or(0, |block| block.row + block.rows)
    }

    /// How many rows each of the sections `counts` holds.
    pub(super) fn of_sections(&self, counts: &[usize]) -> Vec<usize> {
        counts.iter().map(|count| count.div_ceil(self.cells)).collect()
    }

    /// How many items the row `row` holds, if there is one.
    pub(super) fn held(&self, row: usize) -> Option<usize> {
        let block = self.block_of_row(row)?;
        Some(match self.flow {
            GridFlow::Across => self.cells.min(block.items - (row - block.row) * self.cells),
            // The first columns are full, and the last holds the rest.
            GridFlow::Down => (block.items - (row - block.row)).div_ceil(block.rows),
        })
    }

    /// The item in the cell `cell` of the row `row`, if there is one.
    pub(super) fn item(&self, row: usize, cell: usize) -> Option<usize> {
        if cell >= self.held(row)? {
            return None;
        }
        let block = self.block_of_row(row)?;
        let down = row - block.row;
        Some(match self.flow {
            GridFlow::Across => block.item + down * self.cells + cell,
            GridFlow::Down => block.item + cell * block.rows + down,
        })
    }

    /// The row and the cell in it that hold `item`, if there is one.
    pub(super) fn place(&self, item: usize) -> Option<(usize, usize)> {
        let after = self.blocks.partition_point(|block| block.item <= item);
        let block = self.blocks[after.checked_sub(1)?];
        let into = item - block.item;
        if into >= block.items {
            return None;
        }
        Some(match self.flow {
            GridFlow::Across => (block.row + into / self.cells, into % self.cells),
            GridFlow::Down => (block.row + into % block.rows, into / block.rows),
        })
    }

    /// The items from the first to the last that the rows `rows` hold any
    /// of. Where items run down, those of a section the rows are in part
    /// of may lie outside the rows and are among them.
    pub(super) fn span(&self, rows: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
        let last = rows.end.checked_sub(1)?;
        let end = self.item(last, self.held(last)?.checked_sub(1)?)?;
        Some(self.item(rows.start, 0)?.min(end)..end + 1)
    }

    fn block_of_row(&self, row: usize) -> Option<Block> {
        let after = self.blocks.partition_point(|block| block.row <= row);
        let block = self.blocks[after.checked_sub(1)?];
        (row < block.row + block.rows).then_some(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn across(cells: usize, items: usize, sections: Option<&[usize]>) -> Rows {
        Rows::new(cells, GridFlow::Across, items, sections)
    }

    fn down(cells: usize, items: usize, sections: Option<&[usize]>) -> Rows {
        Rows::new(cells, GridFlow::Down, items, sections)
    }

    /// The items of each row.
    fn all(rows: &Rows) -> Vec<Vec<usize>> {
        (0..rows.len())
            .map(|row| (0..rows.cells()).filter_map(|cell| rows.item(row, cell)).collect())
            .collect()
    }

    #[test]
    fn items_fill_rows_of_the_cells_and_the_last_row_holds_the_rest() {
        let rows = across(3, 7, None);
        assert_eq!(all(&rows), [vec![0, 1, 2], vec![3, 4, 5], vec![6]]);
        assert_eq!((rows.held(0), rows.held(2), rows.held(3)), (Some(3), Some(1), None));
    }

    #[test]
    fn no_items_are_no_rows() {
        assert_eq!(across(3, 0, None).len(), 0);
        assert_eq!(down(3, 0, None).len(), 0);
        assert_eq!(across(3, 0, None).place(0), None);
    }

    #[test]
    fn a_section_starts_a_row_of_its_own() {
        let rows = across(3, 7, Some(&[4, 3]));
        assert_eq!(all(&rows), [vec![0, 1, 2], vec![3], vec![4, 5, 6]]);
        assert_eq!(rows.of_sections(&[4, 3]), [2, 1]);
    }

    #[test]
    fn an_empty_section_has_no_rows() {
        let rows = across(2, 3, Some(&[0, 3, 0]));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows.of_sections(&[0, 3, 0]), [0, 2, 0]);
    }

    #[test]
    fn items_that_run_down_fill_each_column_before_the_next() {
        assert_eq!(all(&down(3, 7, None)), [vec![0, 3, 6], vec![1, 4], vec![2, 5]]);
        assert_eq!(all(&down(3, 4, None)), [[0, 2], [1, 3]], "two columns are enough");
        assert_eq!(all(&down(3, 2, None)), [[0, 1]]);
        assert_eq!(all(&down(2, 5, Some(&[3, 2]))), [vec![0, 2], vec![1], vec![3, 4]]);
    }

    #[test]
    fn an_item_is_found_where_it_is() {
        for rows in [
            across(3, 7, Some(&[4, 3])),
            down(3, 8, Some(&[5, 3])),
            down(4, 9, None),
            across(1, 3, None),
        ] {
            for row in 0..rows.len() {
                for cell in 0..rows.cells() {
                    if let Some(item) = rows.item(row, cell) {
                        assert_eq!(rows.place(item), Some((row, cell)), "{rows:?}");
                    }
                }
            }
            let held: usize = (0..rows.len()).filter_map(|row| rows.held(row)).sum();
            assert_eq!(rows.place(held), None);
        }
    }

    #[test]
    fn the_items_of_some_rows_run_from_the_first_to_the_last_of_them() {
        assert_eq!(across(3, 7, None).span(1..3), Some(3..7));
        assert_eq!(down(3, 7, None).span(1..2), Some(1..5));
        assert_eq!(across(3, 7, None).span(0..0), None);
    }
}
