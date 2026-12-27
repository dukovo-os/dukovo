// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rectangles of a picture that changed.
//!
//! A game says what it drew as a list of rectangles. They are clipped to
//! the picture, and those that overlap or touch are joined into one, so
//! that the window server is told of each change once and a buffer is
//! brought up to date by few writes. A list that grows past [`MOST`]
//! rectangles is one rectangle that holds them all: telling more places
//! costs more than copying the space between them.

use window_frame::Rect;

/// How many rectangles a list holds before it becomes one.
pub const MOST: usize = 16;

/// A list of changed rectangles of one picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    rects: Vec<Rect>,
}

/// Whether `one` and `other` share a pixel or lie edge to edge, so that
/// joining them leaves no space between.
fn touch(one: &Rect, other: &Rect) -> bool {
    one.x <= other.right()
        && other.x <= one.right()
        && one.y <= other.bottom()
        && other.y <= one.bottom()
}

/// The smallest rectangle that holds `one` and `other`.
fn joined(one: &Rect, other: &Rect) -> Rect {
    let (x, y) = (one.x.min(other.x), one.y.min(other.y));
    Rect::new(x, y, one.right().max(other.right()) - x, one.bottom().max(other.bottom()) - y)
}

impl Damage {
    /// Notes that `rect` changed, as much of it as lies within `picture`.
    pub fn add(&mut self, rect: &Rect, picture: &Rect) {
        let mut rect = rect.shared(picture);
        if rect.is_empty() {
            return;
        }
        while let Some(at) = self.rects.iter().position(|other| touch(other, &rect)) {
            rect = joined(&self.rects.swap_remove(at), &rect);
        }
        self.rects.push(rect);
        if self.rects.len() > MOST {
            let whole =
                self.rects.iter().skip(1).fold(self.rects[0], |all, rect| joined(&all, rect));
            self.rects = vec![whole];
        }
    }

    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// The rectangles, by the row and then the column of their top left
    /// corners, which leaves the list empty.
    pub fn take(&mut self) -> Vec<Rect> {
        let mut rects = std::mem::take(&mut self.rects);
        rects.sort_by_key(|rect| (rect.y, rect.x));
        rects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Rect = Rect::new(0, 0, 100, 60);

    fn damage_of(rects: &[Rect]) -> Vec<Rect> {
        let mut damage = Damage::default();
        for rect in rects {
            damage.add(rect, &PICTURE);
        }
        damage.take()
    }

    #[test]
    fn a_rectangle_is_clipped_to_the_picture() {
        assert_eq!(damage_of(&[Rect::new(90, 50, 30, 30)]), [Rect::new(90, 50, 10, 10)]);
        assert_eq!(damage_of(&[Rect::new(-5, -5, 10, 10)]), [Rect::new(0, 0, 5, 5)]);
    }

    #[test]
    fn what_is_empty_or_outside_the_picture_is_not_noted() {
        assert!(damage_of(&[Rect::new(10, 10, 0, 5), Rect::new(10, 10, 5, -1)]).is_empty());
        assert!(damage_of(&[Rect::new(100, 0, 10, 10), Rect::new(0, 70, 10, 10)]).is_empty());
        assert!(Damage::default().is_empty());
    }

    #[test]
    fn rectangles_that_overlap_are_one_that_holds_both() {
        let joined = damage_of(&[Rect::new(10, 10, 20, 20), Rect::new(20, 25, 20, 20)]);
        assert_eq!(joined, [Rect::new(10, 10, 30, 35)]);
    }

    #[test]
    fn rectangles_edge_to_edge_are_joined_and_those_a_pixel_apart_are_not() {
        assert_eq!(
            damage_of(&[Rect::new(0, 0, 10, 10), Rect::new(10, 0, 10, 10)]),
            [Rect::new(0, 0, 20, 10)]
        );
        assert_eq!(damage_of(&[Rect::new(0, 0, 10, 10), Rect::new(11, 0, 10, 10)]).len(), 2);
    }

    #[test]
    fn a_rectangle_that_bridges_two_joins_them_all() {
        let all =
            damage_of(&[Rect::new(0, 0, 10, 10), Rect::new(30, 0, 10, 10), Rect::new(5, 5, 30, 3)]);
        assert_eq!(all, [Rect::new(0, 0, 40, 10)]);
    }

    #[test]
    fn rectangles_come_by_row_and_then_by_column() {
        let rects = [Rect::new(50, 30, 5, 5), Rect::new(0, 0, 5, 5), Rect::new(20, 0, 5, 5)];
        assert_eq!(
            damage_of(&rects),
            [Rect::new(0, 0, 5, 5), Rect::new(20, 0, 5, 5), Rect::new(50, 30, 5, 5)]
        );
    }

    #[test]
    fn more_rectangles_than_most_are_one_that_holds_them_all() {
        let apart: Vec<Rect> =
            (0..=MOST as i32).map(|at| Rect::new(at * 5, at * 3, 2, 2)).collect();
        assert_eq!(damage_of(&apart[..MOST]).len(), MOST);
        assert_eq!(damage_of(&apart), [Rect::new(0, 0, MOST as i32 * 5 + 2, MOST as i32 * 3 + 2)]);
    }

    #[test]
    fn taking_the_rectangles_leaves_nothing_noted() {
        let mut damage = Damage::default();
        damage.add(&Rect::new(1, 1, 2, 2), &PICTURE);
        assert!(!damage.is_empty());
        assert_eq!(damage.take().len(), 1);
        assert!(damage.is_empty());
    }
}
