// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Damage: the pixels a frame changes, as a short list of rectangles
//! (section 35.4).
//!
//! A frame draws only its damage, rounded out to whole blocks of pixels, and
//! tells the window server only those rows changed. The list stays short: past
//! [`MOST`] rectangles, the two whose joining adds the fewest pixels become
//! one, so a frame that changes many small places still costs a few
//! rectangles to draw and to send.

use crate::tiles::PixelRect;

mod spots;

pub use spots::{SPOT, Spots, told};

/// The most rectangles a damage keeps apart.
pub const MOST: usize = 8;

impl PixelRect {
    /// The rectangle of `width` by `height` pixels at the origin.
    #[must_use]
    pub const fn sized(width: u16, height: u16) -> Self {
        Self { x: 0, y: 0, width, height }
    }

    /// Whether it has no pixels.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Its right edge, one past its last column.
    #[must_use]
    pub const fn right(&self) -> u32 {
        self.x as u32 + self.width as u32
    }

    /// Its bottom edge, one past its last row.
    #[must_use]
    pub const fn bottom(&self) -> u32 {
        self.y as u32 + self.height as u32
    }

    /// Its pixels.
    #[must_use]
    pub const fn area(&self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Whether every pixel of `other` is one of its own.
    #[must_use]
    pub const fn contains(&self, other: &PixelRect) -> bool {
        other.is_empty()
            || (self.x <= other.x
                && self.y <= other.y
                && other.right() <= self.right()
                && other.bottom() <= self.bottom())
    }

    /// The smallest rectangle holding both.
    #[must_use]
    pub fn union(&self, other: &PixelRect) -> PixelRect {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, bottom) = (self.right().max(other.right()), self.bottom().max(other.bottom()));
        PixelRect::spanning(i64::from(x), i64::from(y), i64::from(right), i64::from(bottom))
    }

    /// The pixels the two share, if any.
    #[must_use]
    pub fn intersect(&self, other: &PixelRect) -> Option<PixelRect> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        let rect =
            PixelRect::spanning(i64::from(x), i64::from(y), i64::from(right), i64::from(bottom));
        (!rect.is_empty()).then_some(rect)
    }

    /// The rectangle from (`x0`, `y0`) to (`x1`, `y1`), cut to the pixels a
    /// rectangle can name: none where it is inside out.
    #[must_use]
    pub fn spanning(x0: i64, y0: i64, x1: i64, y1: i64) -> PixelRect {
        let most = i64::from(u16::MAX);
        let edge = |value: i64| u16::try_from(value.clamp(0, most)).unwrap_or(u16::MAX);
        let (x0, y0) = (edge(x0), edge(y0));
        let (x1, y1) = (edge(x1).max(x0), edge(y1).max(y0));
        PixelRect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
    }

    /// It moved by (`dx`, `dy`), cut to the pixels a rectangle can name.
    #[must_use]
    pub fn shifted(&self, dx: i64, dy: i64) -> PixelRect {
        let (x, y) = (i64::from(self.x) + dx, i64::from(self.y) + dy);
        PixelRect::spanning(x, y, x + i64::from(self.width), y + i64::from(self.height))
    }
}

/// The pixels a frame changes: at most [`MOST`] rectangles, none inside
/// another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    rects: Vec<PixelRect>,
}

impl Damage {
    /// No damage.
    #[must_use]
    pub const fn new() -> Self {
        Self { rects: Vec::new() }
    }

    /// Every pixel of a `width` by `height` target.
    #[must_use]
    pub fn all(width: u16, height: u16) -> Self {
        let mut damage = Self::new();
        damage.add(PixelRect::sized(width, height));
        damage
    }

    /// Whether nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// Its rectangles.
    #[must_use]
    pub fn rects(&self) -> &[PixelRect] {
        &self.rects
    }

    /// The smallest rectangle holding all of it.
    #[must_use]
    pub fn bounds(&self) -> Option<PixelRect> {
        let mut rects = self.rects.iter();
        let first = *rects.next()?;
        Some(rects.fold(first, |all, rect| all.union(rect)))
    }

    /// Adds `rect`. A rectangle inside one it has adds nothing, one it has
    /// inside `rect` goes, and past [`MOST`] the two whose joining adds the
    /// fewest pixels are joined.
    pub fn add(&mut self, rect: PixelRect) {
        if rect.is_empty() || self.rects.iter().any(|kept| kept.contains(&rect)) {
            return;
        }
        self.rects.retain(|kept| !rect.contains(kept));
        self.rects.push(rect);
        while self.rects.len() > MOST {
            self.join_closest();
        }
    }

    /// Adds every rectangle of `other`.
    pub fn join(&mut self, other: &Damage) {
        for rect in &other.rects {
            self.add(*rect);
        }
    }

    /// Its pixels inside `within`.
    #[must_use]
    pub fn within(&self, within: PixelRect) -> Damage {
        let mut damage = Damage::new();
        for rect in &self.rects {
            if let Some(inside) = rect.intersect(&within) {
                damage.add(inside);
            }
        }
        damage
    }

    /// It moved by (`dx`, `dy`), as a layer's damage is moved into its
    /// window's pixels, cut to the pixels a rectangle can name.
    #[must_use]
    pub fn shifted(&self, dx: i64, dy: i64) -> Damage {
        let mut damage = Damage::new();
        for rect in &self.rects {
            damage.add(rect.shifted(dx, dy));
        }
        damage
    }

    /// Forgets it all.
    pub fn clear(&mut self) {
        self.rects.clear();
    }

    /// Joins the two rectangles whose union adds the fewest pixels to
    /// theirs, and drops any the union then holds.
    fn join_closest(&mut self) {
        let mut best = (u64::MAX, 0, 1);
        for i in 0..self.rects.len() {
            for j in i + 1..self.rects.len() {
                let (a, b) = (self.rects[i], self.rects[j]);
                let cost = a.union(&b).area().saturating_sub(a.area() + b.area());
                if cost < best.0 {
                    best = (cost, i, j);
                }
            }
        }
        let (_, i, j) = best;
        let joined = self.rects[i].union(&self.rects[j]);
        self.rects.swap_remove(j);
        self.rects.swap_remove(i);
        self.rects.retain(|kept| !joined.contains(kept));
        self.rects.push(joined);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, width: u16, height: u16) -> PixelRect {
        PixelRect { x, y, width, height }
    }

    #[test]
    fn a_rectangle_inside_another_adds_nothing_and_one_around_others_replaces_them() {
        let mut damage = Damage::new();
        damage.add(rect(10, 10, 5, 5));
        damage.add(rect(12, 12, 2, 2));
        assert_eq!(damage.rects(), [rect(10, 10, 5, 5)]);
        damage.add(rect(100, 0, 4, 4));
        damage.add(rect(0, 0, 50, 50));
        assert_eq!(damage.rects(), [rect(100, 0, 4, 4), rect(0, 0, 50, 50)]);
        damage.add(rect(3, 3, 0, 9));
        assert_eq!(damage.rects().len(), 2, "an empty rectangle adds nothing");
    }

    #[test]
    fn past_the_most_the_closest_two_join() {
        let mut damage = Damage::new();
        for column in 0..u16::try_from(MOST).unwrap() {
            damage.add(rect(column * 100, 0, 10, 10));
        }
        assert_eq!(damage.rects().len(), MOST);
        damage.add(rect(705, 0, 10, 10));
        assert_eq!(damage.rects().len(), MOST);
        assert!(damage.rects().contains(&rect(700, 0, 15, 10)), "{:?}", damage.rects());
        for column in 0..7 {
            assert!(damage.rects().contains(&rect(column * 100, 0, 10, 10)));
        }
    }

    #[test]
    fn many_small_changes_stay_a_few_rectangles_that_cover_them_all() {
        let mut damage = Damage::new();
        let mut added = Vec::new();
        for step in 0..200u16 {
            let at = rect((step * 37) % 900, (step * 53) % 700, 1 + step % 13, 1 + step % 7);
            damage.add(at);
            added.push(at);
        }
        assert!(damage.rects().len() <= MOST);
        for at in added {
            assert!(damage.rects().iter().any(|kept| kept.contains(&at)), "{at:?} lost");
        }
        for (i, a) in damage.rects().iter().enumerate() {
            for (j, b) in damage.rects().iter().enumerate() {
                assert!(i == j || !a.contains(b), "{a:?} holds {b:?}");
            }
        }
    }

    #[test]
    fn damage_moves_and_is_cut_to_what_a_target_holds() {
        let mut damage = Damage::new();
        damage.add(rect(0, 0, 10, 10));
        damage.add(rect(50, 50, 10, 10));
        let moved = damage.shifted(-5, 20);
        assert_eq!(moved.rects(), [rect(0, 20, 5, 10), rect(45, 70, 10, 10)]);
        assert_eq!(
            moved.within(rect(0, 0, 50, 75)).rects(),
            [rect(0, 20, 5, 10), rect(45, 70, 5, 5)]
        );
        assert_eq!(moved.bounds(), Some(rect(0, 20, 55, 60)));
        assert_eq!(Damage::new().bounds(), None);
        assert_eq!(Damage::all(4, 3).rects(), [rect(0, 0, 4, 3)]);
    }

    #[test]
    fn rectangles_meet_join_and_stay_in_the_pixels_they_can_name() {
        let a = rect(0, 0, 10, 10);
        assert_eq!(a.intersect(&rect(10, 0, 5, 5)), None, "edges that touch share no pixel");
        assert_eq!(a.intersect(&rect(5, 5, 10, 10)), Some(rect(5, 5, 5, 5)));
        assert_eq!(a.union(&rect(20, 20, 1, 1)), rect(0, 0, 21, 21));
        assert_eq!(a.union(&PixelRect::default()), a);
        assert_eq!(rect(u16::MAX - 2, 0, 2, 2).shifted(10, 0).width, 0);
        assert_eq!(PixelRect::spanning(-4, -4, 3, 3), rect(0, 0, 3, 3));
    }
}
