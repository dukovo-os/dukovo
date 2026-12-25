// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the rows of a grid list start in its items.
//!
//! A grid list's items run in rows of `columns` cells, a section's last
//! row holding what is left, and a section never shares a row with the
//! next. The list works on the rows, so the grid maps each row to its
//! first item and the number of items it holds, and an item to its row.

/// The rows of a grid list: each one's first item and how many it holds.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Rows {
    /// How many items a full row holds.
    columns: usize,
    rows: Vec<(usize, usize)>,
}

impl Rows {
    /// The rows of `items` items in rows of `columns`, grouped by the
    /// sections `sections` counts, if there are any.
    pub(super) fn new(columns: usize, items: usize, sections: Option<&[usize]>) -> Rows {
        let mut rows = Vec::with_capacity(items.div_ceil(columns));
        let mut start = 0;
        for count in sections.map_or_else(|| vec![items], <[usize]>::to_vec) {
            for first in (start..start + count).step_by(columns) {
                rows.push((first, columns.min(start + count - first)));
            }
            start += count;
        }
        Rows { columns, rows }
    }

    /// How many items a full row holds.
    pub(super) fn columns(&self) -> usize {
        self.columns
    }

    /// How many rows there are.
    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    /// The first item of the row `row` and how many items it holds.
    pub(super) fn get(&self, row: usize) -> Option<(usize, usize)> {
        self.rows.get(row).copied()
    }

    /// The row that holds `item`, if there is one.
    pub(super) fn row_of(&self, item: usize) -> Option<usize> {
        let after = self.rows.partition_point(|(first, _)| *first <= item);
        let row = after.checked_sub(1)?;
        let (first, count) = self.rows[row];
        (item < first + count).then_some(row)
    }
}

/// How many rows each of the sections `counts` holds.
pub(super) fn section_rows(columns: usize, counts: &[usize]) -> Vec<usize> {
    counts.iter().map(|count| count.div_ceil(columns)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_fill_rows_of_the_columns_and_the_last_row_holds_the_rest() {
        let rows = Rows::new(3, 7, None);
        assert_eq!((rows.len(), rows.get(0), rows.get(2)), (3, Some((0, 3)), Some((6, 1))));
        assert_eq!(rows.get(3), None);
    }

    #[test]
    fn no_items_are_no_rows() {
        assert_eq!(Rows::new(3, 0, None).len(), 0);
    }

    #[test]
    fn a_section_starts_a_row_of_its_own() {
        let rows = Rows::new(3, 7, Some(&[4, 3]));
        let all: Vec<_> = (0..rows.len()).filter_map(|row| rows.get(row)).collect();
        assert_eq!(all, [(0, 3), (3, 1), (4, 3)]);
        assert_eq!(section_rows(3, &[4, 3]), [2, 1]);
    }

    #[test]
    fn an_empty_section_has_no_rows() {
        let rows = Rows::new(2, 3, Some(&[0, 3, 0]));
        assert_eq!(rows.len(), 2);
        assert_eq!(section_rows(2, &[0, 3, 0]), [0, 2, 0]);
    }

    #[test]
    fn an_item_is_found_in_its_row() {
        let rows = Rows::new(3, 7, Some(&[4, 3]));
        let found: Vec<_> = (0..7).map(|item| rows.row_of(item)).collect();
        assert_eq!(found, [Some(0), Some(0), Some(0), Some(1), Some(2), Some(2), Some(2)]);
        assert_eq!(rows.row_of(7), None);
    }
}
