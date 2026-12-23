// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The part of a picture that is to be drawn again, as rectangles that
//! do not overlap: what is see-through is laid over each pixel once.

use window_frame::Rect;

/// How many rectangles a region has at most. One more, and it is the
/// rectangle around them all, which costs less than to go through them.
const MOST: usize = 32;

/// Rectangles that do not overlap, none of them empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Region {
    rects: Vec<Rect>,
}

impl Region {
    /// Adds `rect`.
    pub fn add(&mut self, rect: Rect) {
        let mut left = vec![rect];
        for had in &self.rects {
            left = left.into_iter().flat_map(|part| without(part, had)).collect();
        }
        self.rects.extend(left.into_iter().filter(|part| !part.is_empty()));
        if self.rects.len() > MOST {
            self.rects = vec![self.bounds()];
        }
    }

    /// Adds every rectangle of `other`.
    pub fn add_all(&mut self, other: &Region) {
        for rect in &other.rects {
            self.add(*rect);
        }
    }

    /// Leaves out what is not in `within`.
    pub fn cut_to(&mut self, within: &Rect) {
        for rect in &mut self.rects {
            *rect = rect.shared(within);
        }
        self.rects.retain(|rect| !rect.is_empty());
    }

    /// Whether any of it lies in `rect`.
    pub fn meets(&self, rect: &Rect) -> bool {
        self.rects.iter().any(|had| !had.shared(rect).is_empty())
    }

    /// Its rectangles.
    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }

    /// The rectangle around all of it.
    fn bounds(&self) -> Rect {
        let mut all = self.rects.iter().copied();
        let first = all.next().unwrap_or_default();
        all.fold(first, |around, rect| {
            let (x, y) = (around.x.min(rect.x), around.y.min(rect.y));
            let (right, bottom) =
                (around.right().max(rect.right()), around.bottom().max(rect.bottom()));
            Rect::new(x, y, right - x, bottom - y)
        })
    }
}

/// What is left of `rect` without what lies in `out`: above it, below
/// it, and at its two sides.
fn without(rect: Rect, out: &Rect) -> Vec<Rect> {
    let cut = rect.shared(out);
    if cut.is_empty() {
        return vec![rect];
    }
    let parts = [
        Rect::new(rect.x, rect.y, rect.w, cut.y - rect.y),
        Rect::new(rect.x, cut.bottom(), rect.w, rect.bottom() - cut.bottom()),
        Rect::new(rect.x, cut.y, cut.x - rect.x, cut.h),
        Rect::new(cut.right(), cut.y, rect.right() - cut.right(), cut.h),
    ];
    parts.into_iter().filter(|part| !part.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How often each pixel of a square of `side` is in the region.
    fn counted(region: &Region, side: i32) -> Vec<usize> {
        let at = |place: i32| (place % side, place / side);
        (0..side * side)
            .map(|place| {
                let (x, y) = at(place);
                region.rects().iter().filter(|rect| rect.contains(x, y)).count()
            })
            .collect()
    }

    #[test]
    fn rectangles_that_overlap_hold_each_pixel_once() {
        let mut region = Region::default();
        let added =
            [Rect::new(2, 2, 6, 6), Rect::new(5, 5, 6, 6), Rect::new(0, 4, 12, 2), Rect::default()];
        for rect in added {
            region.add(rect);
        }
        let wanted: Vec<usize> = (0..144)
            .map(|place| usize::from(added.iter().any(|r| r.contains(place % 12, place / 12))))
            .collect();
        assert_eq!(counted(&region, 12), wanted);
    }

    #[test]
    fn a_region_of_too_many_rectangles_is_the_one_around_them() {
        let mut region = Region::default();
        for step in 0..=MOST as i32 {
            region.add(Rect::new(step * 3, step, 1, 1));
        }
        let side = MOST as i32;
        assert_eq!(region.rects(), [Rect::new(0, 0, side * 3 + 1, side + 1)]);
    }

    #[test]
    fn a_region_is_cut_and_says_what_it_meets() {
        let mut region = Region::default();
        region.add(Rect::new(-5, -5, 10, 10));
        region.add(Rect::new(50, 50, 4, 4));
        region.cut_to(&Rect::new(0, 0, 20, 20));
        assert_eq!(region.rects(), [Rect::new(0, 0, 5, 5)]);
        assert!(region.meets(&Rect::new(4, 4, 10, 10)));
        assert!(!region.meets(&Rect::new(5, 0, 10, 10)), "a shared edge is no overlap");
    }
}
