// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spots: the pixels a frame of many small moving things changes, as in a
//! game (section 36.5).
//!
//! A [`Damage`](super::Damage) keeps a few rectangles, which a hundred
//! things all over a window soon join into one. Spots are marked in squares
//! of [`SPOT`] pixels instead, one bit each, so that each thing costs the
//! squares it left and those it came to. They are read as rectangles, a run
//! of squares for each row, the runs of rows below one another joined where
//! they are alike.

use crate::tiles::PixelRect;

/// The width and height of a square in pixels: those of the renderer's
/// blocks, which it draws whole.
pub const SPOT: u16 = 4;

/// The most rectangles that spots are read as: past them, runs in a row
/// that are near each other are joined. A hundred small things that move or
/// turn are a few each, which costs far less than to draw what is between.
const MOST_RECTS: usize = 1024;

/// The most rectangles that a window's server is told of: it goes through
/// all of them for each window and each screen.
const MOST_TOLD: usize = 256;

/// The pixels that many small things change, marked in squares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spots {
    /// The pixels they are in.
    size: (u16, u16),
    /// The words that hold a row's squares, the leftmost in the lowest bit.
    words: usize,
    marks: Vec<u64>,
}

impl Spots {
    /// None marked, of `width` by `height` pixels.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Spots {
        let words = usize::from(width.div_ceil(SPOT)).div_ceil(64);
        let rows = usize::from(height.div_ceil(SPOT));
        Spots { size: (width, height), words, marks: vec![0; words * rows] }
    }

    /// The pixels they are in: width and height.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// Whether none is marked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.marks.iter().all(|word| *word == 0)
    }

    /// Marks each square that `rect` touches.
    pub fn add(&mut self, rect: PixelRect) {
        let Some(rect) = rect.intersect(&PixelRect::sized(self.size.0, self.size.1)) else {
            return;
        };
        let last = |end: u32| usize::try_from((end - 1) / u32::from(SPOT)).unwrap_or(0);
        let (left, right) = (usize::from(rect.x / SPOT), last(rect.right()));
        let (top, bottom) = (usize::from(rect.y / SPOT), last(rect.bottom()));
        for row in self.marks.chunks_exact_mut(self.words).take(bottom + 1).skip(top) {
            for (word, marks) in row.iter_mut().enumerate().take(right / 64 + 1).skip(left / 64) {
                let first = left.saturating_sub(word * 64);
                let past = (right + 1 - word * 64).min(64);
                *marks |= u64::MAX << first & u64::MAX >> (64 - past);
            }
        }
    }

    /// Marks what `other`, of as many pixels, has marked.
    pub fn join(&mut self, other: &Spots) {
        debug_assert_eq!(self.size, other.size, "spots of two sizes");
        for (marks, others) in self.marks.iter_mut().zip(&other.marks) {
            *marks |= others;
        }
    }

    /// Forgets them all.
    pub fn clear(&mut self) {
        self.marks.fill(0);
    }

    /// Rectangles that hold every marked square, no two sharing a pixel, from
    /// the top: at most [`MOST_RECTS`], but for spots in more rows than that,
    /// which take one or two for each.
    #[must_use]
    pub fn rects(&self) -> Vec<PixelRect> {
        self.rects_to(MOST_RECTS)
    }

    /// At most `most` rectangles that hold every marked square, but for spots
    /// in more rows than that.
    fn rects_to(&self, most: usize) -> Vec<PixelRect> {
        for gap in [0, 1, 2, 4, 8, 16] {
            let rects = self.rects_over(gap);
            if rects.len() <= most {
                return rects;
            }
        }
        self.rects_over(usize::MAX)
    }

    /// The rectangles, each run going on over at most `gap` squares that are
    /// not marked.
    fn rects_over(&self, gap: usize) -> Vec<PixelRect> {
        let mut rects: Vec<PixelRect> = Vec::new();
        // The rectangles that reach the row above, by where they are.
        let mut open: Vec<usize> = Vec::new();
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for (row, marks) in self.marks.chunks_exact(self.words.max(1)).enumerate() {
            runs_of(marks, gap, &mut runs);
            let mut reaching = Vec::with_capacity(runs.len());
            let mut above = open.iter().copied().peekable();
            for &(start, end) in &runs {
                let place =
                    |square: usize| u16::try_from(square).unwrap_or(u16::MAX).saturating_mul(SPOT);
                let (left, right) = (place(start), place(end).min(self.size.0));
                let (top, bottom) = (place(row), place(row + 1).min(self.size.1));
                while above.next_if(|at| rects[*at].x < left).is_some() {}
                match above.peek() {
                    Some(&at) if rects[at].x == left && rects[at].right() == u32::from(right) => {
                        rects[at].height = bottom - rects[at].y;
                        reaching.push(at);
                    }
                    _ => {
                        reaching.push(rects.len());
                        let (width, height) = (right - left, bottom - top);
                        rects.push(PixelRect { x: left, y: top, width, height });
                    }
                }
            }
            open = reaching;
        }
        rects
    }
}

/// The changed `rects` of a window of `width` by `height` pixels as its server
/// is told of them: the same ones, or fewer that hold them and what lies
/// between, where they are very many.
#[must_use]
pub fn told(rects: &[PixelRect], (width, height): (u16, u16)) -> Vec<PixelRect> {
    if rects.len() <= MOST_TOLD {
        return rects.to_vec();
    }
    let mut spots = Spots::new(width, height);
    rects.iter().for_each(|rect| spots.add(*rect));
    spots.rects_to(MOST_TOLD)
}

/// The runs of marked squares in a row, each from its first to past its last,
/// one run where at most `gap` squares lie between two.
fn runs_of(marks: &[u64], gap: usize, runs: &mut Vec<(usize, usize)>) {
    runs.clear();
    for (word, &marks) in marks.iter().enumerate() {
        let mut left = marks;
        while left != 0 {
            let first = left.trailing_zeros();
            let length = (left >> first).trailing_ones();
            left &= u64::MAX.checked_shl(first + length).unwrap_or(0);
            let at = |bit: u32| word * 64 + usize::try_from(bit).unwrap_or(0);
            let (start, end) = (at(first), at(first + length));
            match runs.last_mut() {
                Some((_, last)) if start - *last <= gap => *last = end,
                _ => runs.push((start, end)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, width: u16, height: u16) -> PixelRect {
        PixelRect { x, y, width, height }
    }

    #[test]
    fn a_thing_marks_the_squares_it_touches() {
        let mut spots = Spots::new(1000, 700);
        assert!(spots.is_empty() && spots.rects().is_empty());
        spots.add(rect(9, 7, 7, 2));
        assert_eq!(spots.rects(), [rect(8, 4, 8, 8)]);
        spots.add(rect(100, 7, 0, 5));
        assert_eq!(spots.rects().len(), 1, "an empty rectangle marks nothing");
        spots.clear();
        assert!(spots.is_empty());
    }

    #[test]
    fn a_run_goes_on_from_one_word_to_the_next_and_ends_at_the_side() {
        let mut spots = Spots::new(1001, 15);
        spots.add(rect(248, 0, 30, 1));
        spots.add(rect(990, 9, 40, 40));
        assert_eq!(spots.rects(), [rect(248, 0, 32, 4), rect(988, 8, 13, 7)]);
        spots.add(rect(0, 0, 1001, 15));
        assert_eq!(spots.rects(), [rect(0, 0, 1001, 15)]);
    }

    #[test]
    fn many_things_are_a_rectangle_each_and_together_hold_all_that_was_added() {
        let mut spots = Spots::new(944, 640);
        let mut added = Vec::new();
        for step in 0..70_u16 {
            let at = rect(step * 131 % 900, step * 77 % 600, 20 + step % 13, 20 + step % 9);
            spots.add(at);
            added.push(at);
        }
        let rects = spots.rects();
        assert!(rects.len() <= MOST_RECTS, "{}", rects.len());
        for (index, one) in rects.iter().enumerate() {
            assert!(rects[index + 1..].iter().all(|other| one.intersect(other).is_none()));
        }
        for thing in added {
            let held: u64 =
                rects.iter().filter_map(|at| at.intersect(&thing)).map(|part| part.area()).sum();
            assert_eq!(held, thing.area(), "{thing:?}");
        }
    }

    #[test]
    fn a_server_is_told_of_few_rectangles_that_hold_all_that_changed() {
        let few = [rect(3, 5, 9, 7), rect(40, 5, 9, 7)];
        assert_eq!(told(&few, (944, 640)), few);
        let many: Vec<PixelRect> =
            (0..600_u16).map(|step| rect(step % 40 * 23, step / 40 * 40, 9, 9)).collect();
        let fewer = told(&many, (944, 640));
        assert!(fewer.len() <= MOST_TOLD, "{}", fewer.len());
        let holds = |thing: &PixelRect| fewer.iter().any(|rect| rect.contains(thing));
        assert!(many.iter().all(holds));
    }

    #[test]
    fn a_window_full_of_dust_is_read_as_few_rectangles() {
        let mut spots = Spots::new(1920, 1080);
        for step in 0..4000_u32 {
            let place = |length: u32, by: u32| u16::try_from(step * by % length).unwrap();
            spots.add(rect(place(1920, 1301), place(1080, 757), 1, 1));
        }
        assert!(spots.rects().len() <= 1080 / usize::from(SPOT) + 1);
        let mut other = Spots::new(1920, 1080);
        other.add(rect(0, 0, 1, 1));
        other.join(&spots);
        assert_eq!(other.rects()[0].y, 0);
    }
}
