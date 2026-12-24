// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Many items chosen at once: those a frame is drawn around, or a section's
//! (`Selecting::by_frame`, `Selecting::by_header`), alone or together with
//! the selection there was.

use std::any::Any;
use std::ops::Range;

/// How items chosen at once meet the selection there was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    /// They are selected beside it, as with Shift held.
    Add,
    /// Those selected before are not, and the others are, as with Ctrl
    /// held.
    Toggle,
    /// They are taken out of it.
    Without,
}

/// Items to select at once.
#[derive(Clone, Copy)]
pub(crate) struct Choice<'a> {
    /// The items' indices, in order.
    pub(crate) items: &'a [Range<usize>],
    /// The selection they meet, as `ListSource::selection` gave it, and
    /// how; without it they are selected alone.
    pub(crate) beside: Option<(&'a dyn Any, Join)>,
    /// The item that Shift extends the selection from after it.
    pub(crate) anchor: Option<usize>,
}

/// The indices of `before` and those of `items` together, or, for
/// [`Join::Toggle`], those in one of the two alone, or, for
/// [`Join::Without`], those of `before` alone. All are in order.
pub(super) fn joined(before: &[usize], items: &[Range<usize>], join: Join) -> Vec<usize> {
    let mut joined = Vec::with_capacity(before.len());
    let mut before = before.iter().copied().peekable();
    for item in items.iter().flat_map(Range::clone) {
        while let Some(earlier) = before.next_if(|earlier| *earlier < item) {
            joined.push(earlier);
        }
        let both = before.next_if_eq(&item).is_some();
        let stays = match join {
            Join::Add => true,
            Join::Toggle => !both,
            Join::Without => false,
        };
        if stays {
            joined.push(item);
        }
    }
    joined.extend(before);
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_join_the_ones_before_in_order_and_toggled_ones_leave() {
        let before = [1, 4, 5, 9];
        assert_eq!(joined(&before, &[0..2, 4..7], Join::Add), [0, 1, 4, 5, 6, 9]);
        assert_eq!(joined(&before, &[0..2, 4..7], Join::Toggle), [0, 6, 9]);
        assert_eq!(joined(&before, &[0..2, 4..7], Join::Without), [9]);
        assert_eq!(joined(&before, &[], Join::Toggle), before);
        assert_eq!(joined(&[], std::slice::from_ref(&(2..4)), Join::Toggle), [2, 3]);
    }
}
