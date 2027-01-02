// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two lists of changes of one text, laid over each other.

use std::ops::Range;

use super::texts::Texts;
use super::{Kind, Ranges, Region, Side};
use crate::compare::Change;

/// Changes of both sides that meet, or one that meets none.
#[derive(Debug)]
pub(super) struct Cluster {
    pub by: By,
    /// What the changes take up together, in the text before and in each
    /// side.
    pub lines: Ranges,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    One,
    Other,
    Both,
}

/// Puts changes together that meet, by what `meet` says of the range so far
/// and of the next one, which starts no earlier.
pub(super) fn clusters(
    one: &[Change],
    other: &[Change],
    meet: fn(&Range<u32>, &Range<u32>) -> bool,
) -> Vec<Cluster> {
    let mut sides = [Walk::new(one), Walk::new(other)];
    let mut clusters = Vec::new();
    loop {
        let first = match (sides[0].next(), sides[1].next()) {
            (None, None) => return clusters,
            (Some(_), None) => 0,
            (None, Some(_)) => 1,
            (Some(one), Some(other)) => {
                usize::from((other.old.start, other.old.end) < (one.old.start, one.old.end))
            }
        };
        let shifts = [sides[0].shift, sides[1].shift];
        let mut base = sides[first].take();
        let mut taken = [first == 0, first == 1];
        while let Some(side) =
            (0..2).find(|side| sides[*side].next().is_some_and(|change| meet(&base, &change.old)))
        {
            base.end = base.end.max(sides[side].take().end);
            taken[side] = true;
        }
        let range = |side: usize| {
            let at = |line: u32, shift: i64| (i64::from(line) + shift) as u32;
            at(base.start, shifts[side])..at(base.end, sides[side].shift)
        };
        clusters.push(Cluster {
            by: match taken {
                [true, true] => By::Both,
                [true, false] => By::One,
                _ => By::Other,
            },
            lines: Ranges { one: range(0), other: range(1), base },
        });
    }
}

/// One side's changes, and how far its lines are from those before.
struct Walk<'a> {
    left: &'a [Change],
    shift: i64,
}

impl<'a> Walk<'a> {
    fn new(changes: &'a [Change]) -> Self {
        Self { left: changes, shift: 0 }
    }

    fn next(&self) -> Option<&'a Change> {
        self.left.first()
    }

    /// Goes past the next change, which there is, and gives its old lines.
    fn take(&mut self) -> Range<u32> {
        let (change, left) = self.left.split_first().expect("a next change was seen");
        self.left = left;
        self.shift += i64::from(change.new.end - change.new.start)
            - i64::from(change.old.end - change.old.start);
        change.old.clone()
    }
}

/// As Git sees it, changes without an unchanged line between them meet.
pub(super) fn touch(before: &Range<u32>, next: &Range<u32>) -> bool {
    next.start <= before.end
}

/// Changes of the same lines meet, and two that put lines in at one point.
/// Beside each other they do not.
pub(super) fn overlap(before: &Range<u32>, next: &Range<u32>) -> bool {
    next.start < before.end || (before.is_empty() && next.is_empty() && before == next)
}

/// The regions of a merge as Git finds them. Its places are those of the
/// level `eager`, which Git's `diff3` style shows; they have no number yet.
pub(super) fn of(texts: &Texts, changes: &[Vec<Change>; 2]) -> Vec<Region> {
    let mut regions = Vec::new();
    let mut done = Ranges::default();
    for cluster in clusters(&changes[0], &changes[1], touch) {
        push_same(&mut regions, &done, &cluster.lines);
        let kind = match cluster.by {
            By::One => Kind::One,
            By::Other => Kind::Other,
            By::Both if changed_alike(texts, changes, &cluster.lines) => Kind::Alike,
            By::Both => Kind::Place(0),
        };
        done = cluster.lines.clone();
        regions.push(Region { kind, lines: cluster.lines });
    }
    let end = |side: Side| texts.of(side).len()..texts.of(side).len();
    let ends = Ranges { base: end(Side::Base), one: end(Side::One), other: end(Side::Other) };
    push_same(&mut regions, &done, &ends);
    regions
}

fn push_same(regions: &mut Vec<Region>, done: &Ranges, next: &Ranges) {
    if done.base.end < next.base.start {
        regions.push(Region {
            kind: Kind::Same,
            lines: Ranges {
                base: done.base.end..next.base.start,
                one: done.one.end..next.one.start,
                other: done.other.end..next.other.start,
            },
        });
    }
}

/// Whether each side made one change there, of the same lines to the same
/// ones.
fn changed_alike(texts: &Texts, changes: &[Vec<Change>; 2], lines: &Ranges) -> bool {
    let is_one_change = |side: &[Change]| {
        side.binary_search_by_key(&lines.base.start, |change| change.old.start)
            .is_ok_and(|at| side[at].old == lines.base)
    };
    is_one_change(&changes[0])
        && is_one_change(&changes[1])
        && texts.of(Side::One).text(lines.one.clone())
            == texts.of(Side::Other).text(lines.other.clone())
}
