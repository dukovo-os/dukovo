// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The room a parent gives a child, and the length an element asks for
//! (section 11.2 of the design).

use crate::layout::Size;

/// Holds the smallest and the largest size a parent allows a child, in logical pixels. A largest
/// size may be infinite: a column in a scroll has no end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constraints {
    /// The smallest size the child may take.
    pub min: Size,
    /// The largest size the child may take.
    pub max: Size,
}

impl Constraints {
    /// Any size from nothing to `max`.
    #[must_use]
    pub const fn loose(max: Size) -> Constraints {
        Constraints { min: Size::new(0.0, 0.0), max }
    }

    /// Exactly `size`.
    #[must_use]
    pub const fn tight(size: Size) -> Constraints {
        Constraints { min: size, max: size }
    }

    /// Exactly `width` wide, and any height: a column of a masonry asks
    /// each picture its height this way.
    #[must_use]
    pub const fn width(width: f64) -> Constraints {
        Constraints { min: Size::new(width, 0.0), max: Size::new(width, f64::INFINITY) }
    }

    /// Any size at all.
    #[must_use]
    pub const fn unbounded() -> Constraints {
        Constraints::loose(Size::new(f64::INFINITY, f64::INFINITY))
    }

    /// The same largest size, with nothing as the smallest.
    #[must_use]
    pub const fn loosen(self) -> Constraints {
        Constraints::loose(self.max)
    }

    /// The largest width allowed, which is infinite when nothing bounds it.
    #[must_use]
    pub const fn max_width(self) -> f64 {
        self.max.width
    }

    /// The largest height allowed.
    #[must_use]
    pub const fn max_height(self) -> f64 {
        self.max.height
    }

    /// `size` brought within the constraints: grown to the smallest size
    /// and cut to the largest on each axis.
    #[must_use]
    pub fn fit(self, size: Size) -> Size {
        Size::new(
            size.width.max(self.min.width).min(self.max.width),
            size.height.max(self.min.height).min(self.max.height),
        )
    }

    /// `size` grown to the smallest size, and not cut: what a container
    /// asks for when its children need more than the largest size.
    pub(crate) fn grow(self, size: Size) -> Size {
        Size::new(size.width.max(self.min.width), size.height.max(self.min.height))
    }

    /// The room left inside a margin of `width` and `height` on each side
    /// pair: what a padded element gives its content.
    pub(crate) fn deflate(self, width: f64, height: f64) -> Constraints {
        let less = |length: f64, by: f64| (length - by).max(0.0);
        Constraints {
            min: Size::new(less(self.min.width, width), less(self.min.height, height)),
            max: Size::new(less(self.max.width, width), less(self.max.height, height)),
        }
    }

    /// The constraints with width and height exchanged, for an element
    /// turned a quarter.
    pub(crate) const fn swapped(self) -> Constraints {
        Constraints {
            min: Size::new(self.min.height, self.min.width),
            max: Size::new(self.max.height, self.max.width),
        }
    }
}

/// Says how long an element is on one axis (section 11.2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// As small as its content allows.
    #[default]
    Shrink,
    /// A share of the room left over, equal with its siblings that also fill.
    Fill,
    /// `n` shares of the room left over, beside siblings that take `Fill`
    /// (one share) or `Share(m)`.
    Share(u32),
    /// Exactly this many logical pixels.
    Fixed(f64),
}

impl Length {
    /// The shares of the room left over that it takes, if it takes any.
    pub(crate) fn shares(self) -> Option<u32> {
        match self {
            Length::Fill => Some(1),
            Length::Share(shares) => Some(shares),
            Length::Shrink | Length::Fixed(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Constraints, Length};
    use crate::layout::Size;

    #[test]
    fn fit_grows_to_the_smallest_and_cuts_to_the_largest() {
        let room = Constraints { min: Size::new(10.0, 10.0), max: Size::new(100.0, 50.0) };
        assert_eq!(room.fit(Size::new(4.0, 70.0)), Size::new(10.0, 50.0));
        assert_eq!(room.fit(Size::new(40.0, 20.0)), Size::new(40.0, 20.0));
        assert_eq!(room.loosen().fit(Size::new(4.0, 4.0)), Size::new(4.0, 4.0));
    }

    #[test]
    fn a_width_constraint_fixes_the_width_and_frees_the_height() {
        let column = Constraints::width(120.0);
        assert_eq!(column.fit(Size::new(300.0, 900.0)), Size::new(120.0, 900.0));
        assert_eq!(column.max_width(), 120.0);
        assert!(column.max_height().is_infinite());
    }

    #[test]
    fn deflating_never_leaves_a_negative_room() {
        let room = Constraints::tight(Size::new(20.0, 8.0)).deflate(22.0, 6.0);
        assert_eq!(room, Constraints::tight(Size::new(0.0, 2.0)));
        assert_eq!(room.swapped(), Constraints::tight(Size::new(2.0, 0.0)));
    }

    #[test]
    fn fill_is_one_share_and_fixed_takes_none() {
        assert_eq!(Length::Fill.shares(), Some(1));
        assert_eq!(Length::Share(3).shares(), Some(3));
        assert_eq!(Length::Fixed(20.0).shares(), None);
        assert_eq!(Length::default(), Length::Shrink);
    }
}
