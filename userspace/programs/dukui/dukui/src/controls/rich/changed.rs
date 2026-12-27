// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stays when the text changes while a person reads it: an answer that
//! grows as it is written, or the page of a text that is typed beside it.
//!
//! The stretches at both ends that are the same in both texts keep what is
//! chosen in them and the place in view. A text that shares less than half
//! with the one before is another one, which is read from its start.

use std::ops::Range;

use super::page::Joined;

/// Which stretches two texts share.
#[derive(Clone, Copy, Debug)]
pub(super) struct Same {
    /// How many at the start.
    head: usize,
    /// How many at the end, after those.
    tail: usize,
    before: usize,
    after: usize,
}

impl Same {
    /// What `before` and `after` share, or none where they are two texts.
    pub(super) fn of(before: &Joined, after: &Joined) -> Option<Same> {
        let (many, now) = (before.leaves(), after.leaves());
        let least = many.min(now);
        let is_same = |old: usize, new: usize| {
            before.text()[before.leaf(old)] == after.text()[after.leaf(new)]
        };
        let head = (0..least).take_while(|at| is_same(*at, *at)).count();
        let tail = (0..least - head).take_while(|at| is_same(many - 1 - at, now - 1 - at)).count();
        // A text of one paragraph that grows shares none that is whole.
        let grows = after.text().starts_with(before.text());
        let is_one = many > 0 && (grows || 2 * (head + tail) >= least.max(1));
        is_one.then_some(Same { head, tail, before: many, after: now })
    }

    /// The stretch that `leaf` is in the text after.
    pub(super) fn leaf(&self, leaf: usize) -> Option<usize> {
        if leaf < self.head {
            Some(leaf)
        } else if leaf >= self.before - self.tail {
            Some(leaf + self.after - self.before)
        } else {
            None
        }
    }

    /// Where the bytes `range` of `before` are in `after`, when they are the
    /// same there. The last stretch may have grown behind them.
    pub(super) fn range(
        &self,
        before: &Joined,
        after: &Joined,
        range: &Range<usize>,
    ) -> Option<Range<usize>> {
        let first = before.leaf_of(range.start);
        let from = match self.leaf(first) {
            Some(leaf) => after.leaf(leaf).start,
            None if first == self.head => after.leaf(first).start,
            None => return None,
        };
        let start = from + range.start - before.leaf(first).start;
        let end = start + range.len();
        let is_same = after.text().get(start..end) == before.text().get(range.clone());
        is_same.then_some(start..end)
    }
}
