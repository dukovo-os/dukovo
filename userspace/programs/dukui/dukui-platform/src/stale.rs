// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a buffer is older than the window's last frame ([`Stale`]).
//!
//! A buffer that was not written for a frame lacks what the frame changed,
//! and copies it from the newest one before it is drawn into again. It is
//! marked in cells of [`ACROSS`] by [`DOWN`] pixels, a bit each, so that a
//! game whose hundred things move all over the window copies those hundred
//! places and not every row between the highest and the lowest of them, and
//! what two frames changed in the same place is copied once. The cells are
//! small because most of what the last frame changed is drawn again by the
//! next: only the edges are left to copy.

use std::ops::Range;

use crate::Rect;
use crate::present::{PIXEL, STRIDE_STEP};

/// The width of a cell in pixels: a line of the processor's cache.
const ACROSS: u32 = 16;
/// The height of a cell in pixels: that of the blocks a renderer draws.
const DOWN: u32 = 4;

/// The parts of a buffer that are older than the last frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stale {
    /// The buffer's width and height in pixels.
    size: (u32, u32),
    /// The words that hold a row's cells, the leftmost in the lowest bit.
    words: usize,
    marks: Vec<u64>,
}

impl Stale {
    /// None of a buffer of `size` pixels.
    #[must_use]
    pub fn nothing(size: (u32, u32)) -> Stale {
        let words = size.0.div_ceil(ACROSS).div_ceil(u64::BITS) as usize;
        Stale { size, words, marks: vec![0; words * size.1.div_ceil(DOWN) as usize] }
    }

    /// All of a buffer of `size` pixels.
    #[must_use]
    pub fn all(size: (u32, u32)) -> Stale {
        let mut stale = Stale::nothing(size);
        stale.add(&[]);
        stale
    }

    /// Whether the buffer holds the last frame.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.marks.iter().all(|word| *word == 0)
    }

    /// Notes that a frame changed `damage`: all of it when that names
    /// nothing.
    pub fn add(&mut self, damage: &[Rect]) {
        let all = [Rect { x: 0, y: 0, width: self.size.0, height: self.size.1 }];
        for rect in if damage.is_empty() { &all[..] } else { damage } {
            let end = |at: u32, length: u32, size: u32| at.saturating_add(length).min(size);
            let across = rect.x..end(rect.x, rect.width, self.size.0);
            let down = rect.y..end(rect.y, rect.height, self.size.1);
            if across.is_empty() || down.is_empty() {
                continue;
            }
            // Every cell that the rectangle touches.
            let columns = across.start / ACROSS..across.end.div_ceil(ACROSS);
            let rows = down.start / DOWN..down.end.div_ceil(DOWN);
            self.each_word(columns, rows, |marks, touched| *marks |= touched);
        }
    }

    /// Notes that a frame draws all of `drawn` itself, whatever is there.
    pub fn remove(&mut self, drawn: &[Rect]) {
        for rect in drawn {
            // Every cell that lies in the rectangle, those at the right and
            // bottom sides being as large as the buffer has pixels for.
            let end = |at: u32, length: u32, size: u32, side: u32| {
                let end = at.saturating_add(length);
                if end >= size { size.div_ceil(side) } else { end / side }
            };
            let columns = rect.x.div_ceil(ACROSS)..end(rect.x, rect.width, self.size.0, ACROSS);
            let rows = rect.y.div_ceil(DOWN)..end(rect.y, rect.height, self.size.1, DOWN);
            if !columns.is_empty() && !rows.is_empty() {
                self.each_word(columns, rows, |marks, within| *marks &= !within);
            }
        }
    }

    /// Has `change` change each word that holds one of the cells of
    /// `columns` in `rows`, which both have some, given the bits of those.
    fn each_word(&mut self, columns: Range<u32>, rows: Range<u32>, change: impl Fn(&mut u64, u64)) {
        let bits = u64::BITS;
        let words = (columns.start / bits) as usize..((columns.end - 1) / bits + 1) as usize;
        let lines = self.marks.chunks_exact_mut(self.words);
        for line in lines.take(rows.end as usize).skip(rows.start as usize) {
            for word in words.clone() {
                let from = word as u32 * bits;
                let first = columns.start.saturating_sub(from);
                let past = (columns.end - from).min(bits);
                change(&mut line[word], u64::MAX << first & u64::MAX >> (bits - past));
            }
        }
    }

    /// The rows from the first that has something stale to the last.
    #[must_use]
    pub fn rows(&self) -> Range<u32> {
        let mut lines = self.marks.chunks_exact(self.words.max(1));
        let stale = |line: &[u64]| line.iter().any(|word| *word != 0);
        let Some(first) = lines.position(stale) else { return 0..0 };
        let last = lines.rposition(stale).map_or(first, |after| first + 1 + after);
        first as u32 * DOWN..((last as u32 + 1) * DOWN).min(self.size.1)
    }

    /// The bytes it takes in a buffer whose rows are `stride` bytes, as
    /// spans of them from the top, each given to `take`: as few as there are
    /// where whole rows lie one after another.
    pub fn each_span(&self, stride: usize, mut take: impl FnMut(Range<usize>)) {
        let (width, height) = self.size;
        // A resize's reserve has rows far longer than the window is wide,
        // which are not worth the copy.
        let tight = stride < width as usize * PIXEL + STRIDE_STEP;
        let columns = width.div_ceil(ACROSS);
        let mut whole: Option<Range<u32>> = None;
        for (row, line) in (0..).zip(self.marks.chunks_exact(self.words.max(1))) {
            let rows = row * DOWN..((row + 1) * DOWN).min(height);
            let runs = || runs(line);
            if tight && runs().next() == Some(0..columns) {
                whole = Some(whole.map_or(rows.start, |rows| rows.start)..rows.end);
                continue;
            }
            if let Some(rows) = whole.take() {
                take(rows.start as usize * stride..rows.end as usize * stride);
            }
            for row in rows {
                let start = row as usize * stride;
                for run in runs() {
                    let left = (run.start * ACROSS) as usize * PIXEL;
                    let right = (run.end * ACROSS).min(width) as usize * PIXEL;
                    take(start + left..start + right);
                }
            }
        }
        if let Some(rows) = whole {
            take(rows.start as usize * stride..rows.end as usize * stride);
        }
    }
}

/// The runs of cells marked in `line`, from the left.
fn runs(line: &[u64]) -> impl Iterator<Item = Range<u32>> {
    // The first cell from `at` on that is marked, or not marked.
    let next = move |at: u32, marked: bool| {
        let (word, bit) = ((at / u64::BITS) as usize, at % u64::BITS);
        let seen = |word: u64| if marked { word } else { !word };
        let first = seen(*line.get(word)?) >> bit << bit;
        let found = (word..).zip(
            std::iter::once(first).chain(line[word + 1..].iter().map(move |word| seen(*word))),
        );
        found
            .filter(|(_, word)| *word != 0)
            .map(|(at, word)| at as u32 * u64::BITS + word.trailing_zeros())
            .next()
    };
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = next(at, true)?;
        let end = next(start, false).unwrap_or(line.len() as u32 * u64::BITS);
        at = end;
        Some(start..end)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    fn spans(stale: &Stale, stride: usize) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        stale.each_span(stride, |span| spans.push(span));
        spans
    }

    #[test]
    fn a_change_marks_the_cells_it_touches_and_a_frame_unmarks_those_it_draws_whole() {
        let mut stale = Stale::nothing((1000, 99));
        assert_eq!((stale.is_empty(), stale.rows()), (true, 0..0));
        stale.add(&[rect(70, 21, 1, 1), rect(990, 90, 500, 500), rect(3, 3, 0, 9)]);
        assert_eq!(stale.rows(), 20..99);
        let stride = 4096;
        // The cell of the one pixel, 16 by 4 from (64, 20), and those at the
        // lower right corner, cut by it.
        let mut expected: Vec<_> =
            (20..24).map(|row| row * stride + 256..row * stride + 320).collect();
        expected.extend((88..99).map(|row| row * stride + 976 * 4..row * stride + 4000));
        assert_eq!(spans(&stale, stride), expected);
        stale.remove(&[rect(64, 20, 15, 4)]);
        assert_eq!(stale.rows(), 20..99, "a column of the cell is not drawn");
        stale.remove(&[rect(64, 20, 16, 4)]);
        assert_eq!(stale.rows(), 88..99);
        stale.remove(&[rect(976, 88, 24, 11)]);
        assert!(stale.is_empty());
    }

    #[test]
    fn whole_rows_are_one_span_but_in_a_resize_s_reserve() {
        let all = Stale::all((100, 50));
        assert_eq!(spans(&all, 512), std::slice::from_ref(&(0..512 * 50)));
        assert_eq!(spans(&all, 4096).len(), 50);
        assert_eq!(spans(&all, 4096)[49], 4096 * 49..4096 * 49 + 400);
        let mut parts = Stale::nothing((100, 50));
        parts.add(&[rect(0, 0, 100, 1), rect(0, 40, 100, 1)]);
        assert_eq!(spans(&parts, 512), [0..512 * 4, 512 * 40..512 * 44]);
    }

    #[test]
    fn no_size_at_all_has_nothing_stale() {
        let mut none = Stale::all((0, 0));
        none.remove(&[rect(0, 0, 9, 9)]);
        assert!(none.is_empty() && spans(&none, 256).is_empty());
    }

    #[test]
    fn the_spans_hold_what_a_picture_of_single_pixels_does() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut below = |most: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % u64::from(most)) as u32
        };
        for _ in 0..300 {
            let size = (1 + below(9000), 1 + below(60));
            let stride = crate::present::stride_of(size.0 + below(2) * below(600));
            let mut stale = Stale::nothing(size);
            let mut needed = vec![false; (size.0 * size.1) as usize];
            for _ in 0..below(8) {
                let part = rect(below(size.0), below(size.1), 1 + below(700), 1 + below(40));
                let adds = below(3) > 0;
                if adds {
                    stale.add(&[part]);
                } else {
                    stale.remove(&[part]);
                }
                for y in part.y..(part.y + part.height).min(size.1) {
                    for x in part.x..(part.x + part.width).min(size.0) {
                        needed[(y * size.0 + x) as usize] = adds;
                    }
                }
            }
            let mut last = 0;
            let mut held = vec![false; stride * size.1 as usize / PIXEL];
            stale.each_span(stride, |span| {
                assert!(span.start >= last, "from the top, none twice");
                last = span.end;
                held[span.start / PIXEL..span.end / PIXEL].fill(true);
            });
            for (at, _) in needed.iter().enumerate().filter(|(_, needed)| **needed) {
                let (x, y) = (at % size.0 as usize, at / size.0 as usize);
                assert!(held[y * stride / PIXEL + x], "({x}, {y}) of {size:?}");
            }
        }
    }
}
