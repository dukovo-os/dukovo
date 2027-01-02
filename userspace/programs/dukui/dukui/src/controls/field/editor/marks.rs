// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ranges of a document that each mean something, kept in order: the
//! decorations, the mistakes, the finds and the gutter's marks of an editor
//! (section 14.6 of the design).
//!
//! The marks are sorted once, when they are made. What touches a range is
//! found by a binary search over a tree of how far each half reaches, so a
//! frame costs the same with ten marks as with ten thousand, and an edit
//! moves them all in one walk ([`Marks::moved`]). When a mark shows in the
//! wrong place after an edit, look at [`Moves::map`].

use std::cmp::Reverse;
use std::ops::Range;

use dukui_text::edit::Change;

#[cfg(test)]
thread_local! {
    /// How many marks the searches have looked at, for tests of the work a
    /// frame does.
    pub(in crate::controls::field) static LOOKED_AT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A range of a document and what it means.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mark<L> {
    pub(super) range: Range<usize>,
    pub(super) what: L,
}

/// Marks in the order of where they start, and a longer one before the
/// ones inside it that start with it.
#[derive(Clone, Debug)]
pub(super) struct Marks<L> {
    items: Vec<Mark<L>>,
    /// A tree of the farthest end of each half, half of a half and so on:
    /// node 1 is of all marks, and the halves of node `n` are `2n` and
    /// `2n + 1`.
    ends: Vec<usize>,
}

/// Where a mark is among the others.
fn order<L>(mark: &Mark<L>) -> (usize, Reverse<usize>) {
    (mark.range.start, Reverse(mark.range.end))
}

impl<L> Default for Marks<L> {
    fn default() -> Marks<L> {
        Marks { items: Vec::new(), ends: Vec::new() }
    }
}

/// The same marks, whatever was worked out from them.
impl<L: PartialEq> PartialEq for Marks<L> {
    fn eq(&self, other: &Marks<L>) -> bool {
        self.items == other.items
    }
}

impl<L> Marks<L> {
    pub(super) fn new(marks: impl IntoIterator<Item = (Range<usize>, L)>) -> Marks<L> {
        let mut items: Vec<Mark<L>> =
            marks.into_iter().map(|(range, what)| Mark { range, what }).collect();
        items.sort_by_key(order);
        let mut marks = Marks { items, ends: Vec::new() };
        marks.find_ends();
        marks
    }

    /// The marks, in order.
    pub(super) fn all(&self) -> &[Mark<L>] {
        &self.items
    }

    /// How many leaves the tree has: the marks, up to a power of two.
    fn leaves(&self) -> usize {
        self.items.len().next_power_of_two()
    }

    fn find_ends(&mut self) {
        let leaves = self.leaves();
        self.ends.clear();
        self.ends.resize(2 * leaves, 0);
        for (end, mark) in self.ends[leaves..].iter_mut().zip(&self.items) {
            *end = mark.range.end;
        }
        let mut under = leaves;
        while under > 1 {
            let (above, below) = self.ends.split_at_mut(under);
            let (halves, _) = below[..under].as_chunks::<2>();
            for (end, [first, second]) in above[under / 2..].iter_mut().zip(halves) {
                *end = *first.max(second);
            }
            under /= 2;
        }
    }

    /// The marks that touch `range`, in order: those that share a byte with
    /// it or meet it at an end.
    pub(super) fn touching(&self, range: &Range<usize>) -> Vec<&Mark<L>> {
        let mut found = Vec::new();
        let before = self.items.partition_point(|mark| mark.range.start <= range.end);
        if before > 0 {
            self.reaching(1, 0..self.leaves(), before, range.start, &mut found);
        }
        found
    }

    /// Adds the marks of the first `before` that end at `from` or later, of
    /// those below `node`, which are `under`.
    fn reaching<'m>(
        &'m self,
        node: usize,
        under: Range<usize>,
        before: usize,
        from: usize,
        found: &mut Vec<&'m Mark<L>>,
    ) {
        if under.start >= before || self.ends[node] < from {
            return;
        }
        if under.len() == 1 {
            #[cfg(test)]
            LOOKED_AT.set(LOOKED_AT.get() + 1);
            found.push(&self.items[under.start]);
            return;
        }
        let middle = under.start + under.len() / 2;
        self.reaching(2 * node, under.start..middle, before, from, found);
        self.reaching(2 * node + 1, middle..under.end, before, from, found);
    }

    /// Moves the marks with their text through `changes`, sorted and apart.
    /// Text put in at an edge of a mark stays outside it, and a mark whose
    /// text is all gone goes with it.
    pub(super) fn moved(&mut self, changes: &[Change]) {
        let (Some(first), Some(last)) = (changes.first(), changes.last()) else { return };
        if self.items.is_empty() {
            return;
        }
        let moves = Moves::new(changes);
        let all = moves.shifts[changes.len()];
        self.items.retain_mut(|mark| {
            // Most marks are before all of the changes or after them.
            if mark.range.end < first.range.start {
                return true;
            }
            if mark.range.start > last.range.end {
                mark.range = mark.range.start.saturating_add_signed(all)
                    ..mark.range.end.saturating_add_signed(all);
                return true;
            }
            let empty = mark.range.is_empty();
            mark.range = moves.range(&mark.range);
            empty || !mark.range.is_empty()
        });
        // Text put in where several marks start moves those with text on and
        // leaves the empty ones.
        if !self.items.is_sorted_by_key(order) {
            self.items.sort_by_key(order);
        }
        self.find_ends();
    }
}

/// Changes made together, ready to say where each offset went.
pub(super) struct Moves<'c> {
    changes: &'c [Change],
    /// How far the text after each change moved, and after none.
    shifts: Vec<isize>,
}

impl<'c> Moves<'c> {
    pub(super) fn new(changes: &'c [Change]) -> Moves<'c> {
        let mut shift = 0;
        let mut shifts = Vec::with_capacity(changes.len() + 1);
        shifts.push(0);
        shifts.extend(changes.iter().map(|change| {
            shift += change.text.len().cast_signed() - change.range.len().cast_signed();
            shift
        }));
        Moves { changes, shifts }
    }

    /// Where `offset` is after the changes. One inside text that was
    /// replaced goes to its start, or `after` it; and so does one where text
    /// was put in.
    pub(super) fn map(&self, offset: usize, after: bool) -> usize {
        let at = self.changes.partition_point(|change| change.range.end < offset);
        let shift = self.shifts[at];
        match self.changes.get(at) {
            Some(change) if change.range.start <= offset => {
                let start = change.range.start.saturating_add_signed(shift);
                // The start of what was replaced is outside it.
                let edge = offset == change.range.start && !change.range.is_empty();
                if after && !edge { start + change.text.len() } else { start }
            }
            _ => offset.saturating_add_signed(shift),
        }
    }

    /// Where the text of `range` is after the changes.
    pub(super) fn range(&self, range: &Range<usize>) -> Range<usize> {
        if range.is_empty() {
            let at = self.map(range.start, false);
            return at..at;
        }
        let start = self.map(range.start, true);
        // An end where text was replaced from its start on stands after what
        // came in its place only when it was inside it.
        let end = self.end(range.end);
        start..end.max(start)
    }

    /// Where the end of a range at `offset` is: before text put in there,
    /// and after what replaced the text it ends.
    fn end(&self, offset: usize) -> usize {
        let at = self.changes.partition_point(|change| change.range.end < offset);
        let replaced = self.changes.get(at).is_some_and(|change| {
            !change.range.is_empty() && change.range.start < offset && offset <= change.range.end
        });
        self.map(offset, replaced)
    }
}

/// `parts`, ranges in the order of where they start, as ranges apart: where
/// several overlap, the one that starts last counts.
pub(super) fn flat<T: Copy>(
    parts: impl IntoIterator<Item = (Range<usize>, T)>,
) -> Vec<(Range<usize>, T)> {
    let mut flat = Vec::new();
    let mut at = 0;
    let mut open: Vec<(usize, T)> = Vec::new();
    let mut close = |open: &mut Vec<(usize, T)>, at: &mut usize, until: usize| {
        while let Some(&(end, what)) = open.last() {
            let to = end.min(until);
            if *at < to {
                flat.push((*at..to, what));
                *at = to;
            }
            if end > until {
                break;
            }
            open.pop();
        }
    };
    for (range, what) in parts {
        close(&mut open, &mut at, range.start);
        at = at.max(range.start);
        open.push((range.end, what));
    }
    close(&mut open, &mut at, usize::MAX);
    flat
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(range: Range<usize>, text: &str) -> Change {
        Change { range, text: text.to_owned() }
    }

    fn ranges(marks: &Marks<u32>) -> Vec<(Range<usize>, u32)> {
        marks.all().iter().map(|mark| (mark.range.clone(), mark.what)).collect()
    }

    #[test]
    fn a_mark_moves_with_its_text_and_not_with_what_is_typed_beside_it() {
        let cases = [
            (vec![change(0..0, "ab")], Some(12..15)),
            (vec![change(10..10, "ab")], Some(12..15)),
            (vec![change(13..13, "ab")], Some(10..13)),
            (vec![change(11..11, "ab")], Some(10..15)),
            (vec![change(11..12, "")], Some(10..12)),
            (vec![change(9..11, "xyz")], Some(12..14)),
            (vec![change(12..14, "xyz")], Some(10..15)),
            (vec![change(10..13, "")], None),
            (vec![change(8..20, "")], None),
            (vec![change(0..5, ""), change(6..6, "ab"), change(20..21, "")], Some(7..10)),
        ];
        for (changes, wanted) in cases {
            let mut marks = Marks::new([(10..13, 1)]);
            marks.moved(&changes);
            assert_eq!(ranges(&marks).pop().map(|(range, _)| range), wanted, "{changes:?}");
        }
    }

    #[test]
    fn a_mark_with_no_text_stays() {
        let mut marks = Marks::new([(5..5, 1)]);
        marks.moved(&[change(3..8, "")]);
        assert_eq!(ranges(&marks), [(3..3, 1)]);
    }

    #[test]
    fn marks_that_start_together_stay_in_order_when_text_comes_between() {
        let mut marks = Marks::new([(5..5, 1), (5..8, 2), (6..6, 3)]);
        marks.moved(&[change(5..5, "ab")]);
        assert_eq!(ranges(&marks), [(5..5, 1), (7..10, 2), (8..8, 3)]);
    }

    #[test]
    fn a_search_gives_what_touches_and_looks_at_nothing_else() {
        // One mark over the whole text, and ten thousand words.
        let words = (0..10_000).map(|at| (at * 10..at * 10 + 5, 1));
        let marks = Marks::new(words.chain([(0..100_000, 2)]));
        LOOKED_AT.set(0);
        let found: Vec<_> =
            marks.touching(&(50_002..50_020)).iter().map(|mark| mark.range.clone()).collect();
        assert_eq!(found, [0..100_000, 50_000..50_005, 50_010..50_015, 50_020..50_025]);
        assert_eq!(LOOKED_AT.get(), found.len());
        assert!(Marks::<u32>::default().touching(&(0..10)).is_empty());
    }

    #[test]
    fn of_ranges_that_overlap_the_inner_one_counts() {
        let parts = [(0..10, 'a'), (2..5, 'b'), (3..4, 'c'), (8..12, 'd'), (20..22, 'e')];
        let wanted = [
            (0..2, 'a'),
            (2..3, 'b'),
            (3..4, 'c'),
            (4..5, 'b'),
            (5..8, 'a'),
            (8..12, 'd'),
            (20..22, 'e'),
        ];
        assert_eq!(flat(parts), wanted);
    }
}
