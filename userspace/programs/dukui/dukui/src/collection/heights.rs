// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a list's rows sit (section 13.4): rows of one height placed by
//! arithmetic, and rows of other heights estimated until they are
//! measured.
//!
//! Every row is taken to be as tall as the first one measured. A row
//! measured otherwise keeps its difference in a Fenwick tree, made only
//! then, so a list of a million rows of one height holds nothing per row,
//! and one whose rows differ finds any row's place, and the row at any
//! place, in O(log n).

use std::ops::Range;

#[cfg(test)]
thread_local! {
    /// How many tops the heights of this thread found, for the tests that
    /// count the work of a lookup.
    pub(crate) static TOPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The tops and heights of a run of rows, in logical pixels.
#[derive(Clone, Debug)]
pub(crate) struct Heights {
    count: usize,
    /// The height of a row not measured yet.
    estimate: f64,
    /// The Fenwick tree of each row's height less the estimate, indexed
    /// from 1, once a row has differed from the estimate.
    tree: Option<Vec<f64>>,
}

impl Heights {
    /// `count` rows, each taken to be `estimate` tall.
    pub(crate) fn new(count: usize, estimate: f64) -> Heights {
        Heights { count, estimate: estimate.max(0.0), tree: None }
    }

    /// Rows of the heights `heights`, each finite, in time in proportion to
    /// their number: measured one after another each takes a walk up the
    /// tree.
    pub(crate) fn of(heights: impl ExactSizeIterator<Item = f64>, estimate: f64) -> Heights {
        let mut rows = Heights::new(heights.len(), estimate);
        let mut tree = vec![0.0; rows.count + 1];
        for (index, height) in heights.enumerate() {
            let at = index + 1;
            tree[at] += height.max(0.0) - rows.estimate;
            // The node that covers this one has all of it now.
            let around = at + at.isolate_lowest_one();
            if around <= rows.count {
                tree[around] += tree[at];
            }
        }
        rows.tree = Some(tree);
        rows
    }

    pub(crate) fn len(&self) -> usize {
        self.count
    }

    /// The height a row not measured yet is taken to have.
    pub(crate) fn estimate(&self) -> f64 {
        self.estimate
    }

    /// Whether every row is placed by arithmetic: none was measured at
    /// another height than the estimate.
    pub(crate) fn uniform(&self) -> bool {
        self.tree.is_none()
    }

    /// The top of row `index`, or the bottom of the last for `len()`.
    pub(crate) fn top(&self, index: usize) -> f64 {
        #[cfg(test)]
        TOPS.set(TOPS.get() + 1);
        let index = index.min(self.count);
        // A row count fits an f64 exactly far beyond any list's length.
        index as f64 * self.estimate + self.tree.as_ref().map_or(0.0, |tree| prefix(tree, index))
    }

    /// The height of row `index`.
    pub(crate) fn height(&self, index: usize) -> f64 {
        self.top(index + 1) - self.top(index)
    }

    /// The height of every row together.
    pub(crate) fn total(&self) -> f64 {
        self.top(self.count)
    }

    /// The row that `y` falls in: the last whose top is at or above it,
    /// the first for a `y` above the rows and the last for one below.
    pub(crate) fn at(&self, y: f64) -> usize {
        if self.count == 0 {
            return 0;
        }
        let last = self.count - 1;
        let Some(tree) = &self.tree else {
            if self.estimate <= 0.0 {
                return 0;
            }
            // Within the rows, the quotient is a row index and fits a usize.
            return ((y / self.estimate).floor().max(0.0) as usize).min(last);
        };
        // Binary lifting down the tree finds the most rows whose sum is at
        // most `y`, as every row's height is positive.
        let mut rows = 0;
        let mut above = 0.0;
        let mut step = (self.count + 1).next_power_of_two() / 2;
        while step > 0 {
            let next = rows + step;
            if next <= self.count {
                let top = next as f64 * self.estimate + above + tree[next];
                if top <= y {
                    rows = next;
                    above += tree[next];
                }
            }
            step /= 2;
        }
        rows.min(last)
    }

    /// Row `index` measured `height` tall. Returns how much taller it is
    /// than it was taken to be, which moves every row below it.
    pub(crate) fn measure(&mut self, index: usize, height: f64) -> f64 {
        if index >= self.count || !height.is_finite() {
            return 0.0;
        }
        let height = height.max(0.0);
        let change = height - self.height(index);
        if change == 0.0 {
            return 0.0;
        }
        let count = self.count;
        let tree = self.tree.get_or_insert_with(|| vec![0.0; count + 1]);
        let mut at = index + 1;
        while at <= count {
            tree[at] += change;
            at += at.isolate_lowest_one();
        }
        change
    }

    /// The first row measured: every row not measured yet is taken to be
    /// as tall, so a list of rows of one height is placed by arithmetic.
    pub(crate) fn set_estimate(&mut self, estimate: f64) {
        if estimate.is_finite() && estimate > 0.0 {
            self.estimate = estimate;
            self.tree = None;
        }
    }

    /// `count` rows in place of these: rows other than before, whose
    /// heights are taken to be the estimate until they are measured again.
    pub(crate) fn reset(&mut self, count: usize) {
        self.count = count;
        self.tree = None;
    }

    /// `count` rows, the first and the last as tall as they were, any rows
    /// added at the end taken to be the estimate.
    pub(crate) fn resize(&mut self, count: usize) {
        if let Some(tree) = &mut self.tree {
            // A node covers only rows at or before its own, so the rows
            // cut off at the end take nothing else with them, and a node
            // added at the end sums the rows before it, none measured yet.
            tree.truncate(count + 1);
            for at in tree.len()..=count {
                let first = at - at.isolate_lowest_one();
                let sum = prefix(tree, at - 1) - prefix(tree, first);
                tree.push(sum);
            }
        }
        self.count = count;
    }

    /// The rows `rows` taken to be the estimate until they are measured
    /// again.
    pub(crate) fn forget(&mut self, rows: Range<usize>) {
        if self.tree.is_none() {
            return;
        }
        for index in rows.start..rows.end.min(self.count) {
            self.measure(index, self.estimate);
        }
    }
}

/// The sum of the first `rows` entries of the Fenwick tree `tree`.
fn prefix(tree: &[f64], rows: usize) -> f64 {
    let mut sum = 0.0;
    let mut at = rows;
    while at > 0 {
        sum += tree[at];
        at &= at - 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_one_height_are_placed_by_arithmetic_and_hold_nothing_per_row() {
        let rows = Heights::new(1_000_000, 24.0);
        assert!(rows.uniform());
        assert_eq!(rows.top(10), 240.0);
        assert_eq!(rows.total(), 24_000_000.0);
        assert_eq!(rows.at(239.9), 9);
        assert_eq!(rows.at(240.0), 10);
        assert_eq!(rows.at(-5.0), 0, "above the rows, the first");
        assert_eq!(rows.at(1e12), 999_999, "below them, the last");
    }

    #[test]
    fn a_measured_row_moves_the_rows_below_it_and_is_found_by_its_place() {
        let mut rows = Heights::new(100, 20.0);
        assert_eq!(rows.measure(3, 50.0), 30.0);
        assert_eq!(rows.measure(3, 50.0), 0.0, "measured the same again, nothing moves");
        assert_eq!(rows.measure(7, 10.0), -10.0);
        assert!(!rows.uniform());
        assert_eq!((rows.top(3), rows.top(4), rows.top(8)), (60.0, 110.0, 180.0));
        assert_eq!((rows.height(3), rows.height(7)), (50.0, 10.0));
        assert_eq!(rows.total(), 2_020.0);
        for (y, row) in [(59.0, 2), (60.0, 3), (109.0, 3), (110.0, 4), (175.0, 7), (180.0, 8)] {
            assert_eq!(rows.at(y), row, "at {y}");
        }
    }

    #[test]
    fn the_row_at_a_place_matches_a_walk_down_every_row() {
        let mut rows = Heights::new(257, 18.0);
        for index in (0..257).step_by(5) {
            rows.measure(index, 6.0 + (index % 13) as f64 * 3.0);
        }
        let mut top = 0.0;
        for index in 0..257 {
            assert_eq!(rows.top(index), top, "the top of {index}");
            let height = rows.height(index);
            assert_eq!(rows.at(top), index);
            assert_eq!(rows.at(top + height / 2.0), index);
            top += height;
        }
    }

    #[test]
    fn rows_made_at_once_are_as_those_measured_one_by_one() {
        for count in [0, 1, 2, 7, 64, 257] {
            let height = |index: usize| 6.0 + (index % 13) as f64 * 3.0;
            let mut one_by_one = Heights::new(count, 18.0);
            (0..count).for_each(|index| {
                one_by_one.measure(index, height(index));
            });
            let mut at_once = Heights::of((0..count).map(height), 18.0);
            for index in 0..=count {
                assert_eq!(at_once.top(index), one_by_one.top(index), "{index} of {count}");
            }
            at_once.measure(count / 2, 100.0);
            one_by_one.measure(count / 2, 100.0);
            assert_eq!(at_once.total(), one_by_one.total());
        }
    }

    #[test]
    fn a_new_estimate_or_new_rows_forget_what_was_measured() {
        let mut rows = Heights::new(10, 0.0);
        assert_eq!(rows.at(30.0), 0, "rows of no height are all at the top");
        rows.set_estimate(32.0);
        assert_eq!(rows.total(), 320.0);
        rows.measure(0, 40.0);
        rows.reset(4);
        assert_eq!((rows.len(), rows.total(), rows.uniform()), (4, 128.0, true));
        rows.set_estimate(f64::NAN);
        assert_eq!(rows.estimate(), 32.0, "no estimate from a height that is no number");
        assert_eq!(rows.measure(9, 10.0), 0.0, "no row 9");
    }

    #[test]
    fn rows_added_or_cut_at_the_end_keep_the_heights_of_the_rest() {
        let mut rows = Heights::new(10, 20.0);
        rows.measure(2, 50.0);
        rows.measure(9, 30.0);
        rows.resize(14);
        assert_eq!(rows.len(), 14);
        assert_eq!((rows.height(2), rows.height(9), rows.height(12)), (50.0, 30.0, 20.0));
        assert_eq!(rows.total(), 320.0);
        rows.resize(5);
        assert_eq!((rows.len(), rows.height(2), rows.total()), (5, 50.0, 130.0));
        rows.resize(8);
        assert_eq!((rows.height(2), rows.height(7), rows.total()), (50.0, 20.0, 190.0));
    }

    #[test]
    fn forgotten_rows_go_back_to_the_estimate_and_the_rows_below_move_up() {
        let mut rows = Heights::new(20, 20.0);
        rows.measure(3, 60.0);
        rows.measure(4, 10.0);
        rows.measure(8, 35.0);
        rows.forget(3..5);
        assert_eq!((rows.height(3), rows.height(4), rows.height(8)), (20.0, 20.0, 35.0));
        assert_eq!(rows.top(9), 8.0 * 20.0 + 35.0);
        rows.forget(18..40);
        assert_eq!(rows.len(), 20, "rows past the end are not there to forget");
    }

    #[test]
    fn heights_that_grow_shrink_and_forget_agree_with_a_list_of_every_height() {
        let mut rows = Heights::new(1, 16.0);
        let mut heights = vec![16.0];
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % bound
        };
        for step in 0..400 {
            match next(4) {
                0 => {
                    let count = 1 + next(300) as usize;
                    rows.resize(count);
                    heights.resize(count, 16.0);
                }
                1 => {
                    let start = next(heights.len() as u64) as usize;
                    let end = (start + next(20) as usize).min(heights.len());
                    rows.forget(start..end);
                    heights[start..end].fill(16.0);
                }
                _ => {
                    let at = next(heights.len() as u64) as usize;
                    let height = 4.0 + next(60) as f64;
                    rows.measure(at, height);
                    heights[at] = height;
                }
            }
            let mut top = 0.0;
            for (index, height) in heights.iter().enumerate() {
                assert_eq!(rows.top(index), top, "the top of row {index} after step {step}");
                top += height;
            }
            assert_eq!(rows.total(), top, "the total after step {step}");
        }
    }
}
