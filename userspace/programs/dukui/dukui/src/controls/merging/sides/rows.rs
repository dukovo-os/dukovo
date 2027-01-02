// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which lines of the two sides stand in each row. It knows no window: every
//! row is a line high, so a row's number says where it is.
//!
//! Beside each other, a region takes as many rows as the longer side has lines
//! of it. In one lane, lines that are the same show once, and where the sides
//! differ each side's lines stand under its name.

use std::ops::Range;

use crate::merging::{Kind, MergeDraft, Region, Side};

/// A row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    /// A line of the one side, of the other, or of each.
    Lines { region: usize, one: Option<usize>, other: Option<usize> },
    /// The words over the text from before, and over a side's lines in one lane.
    Name { region: usize, of: Side },
    /// A line of the text from before.
    Before { region: usize, line: usize },
}

impl Row {
    pub(super) fn region(self) -> usize {
        match self {
            Row::Lines { region, .. } | Row::Name { region, .. } | Row::Before { region, .. } => {
                region
            }
        }
    }

    /// The line of a side that is in it.
    pub(super) fn line(self, side: Side) -> Option<usize> {
        match (self, side) {
            (Row::Lines { one, .. }, Side::One) => one,
            (Row::Lines { other, .. }, Side::Other) => other,
            (Row::Before { line, .. }, Side::Base) => Some(line),
            _ => None,
        }
    }
}

/// The rows of a draft.
#[derive(Debug, Default)]
pub(super) struct Rows {
    beside: bool,
    /// The region whose text from before shows.
    before: Option<usize>,
    /// Where each region's rows begin, and past the last where they end.
    starts: Vec<usize>,
}

impl Rows {
    pub(super) fn new(draft: &MergeDraft, beside: bool) -> Rows {
        let before = draft.at().filter(|_| draft.shows_before());
        let mut rows = Rows { beside, before, starts: Vec::new() };
        let mut start = 0;
        rows.starts.reserve(draft.regions().len() + 1);
        for (number, region) in draft.regions().iter().enumerate() {
            rows.starts.push(start);
            start += rows.before_rows(number, region) + rows.own_rows(region);
        }
        rows.starts.push(start);
        rows
    }

    /// How many rows the text from before takes.
    fn before_rows(&self, number: usize, region: &Region) -> usize {
        if self.before == Some(number) { 1 + region.lines.base.len() } else { 0 }
    }

    /// How many rows the sides' lines of `region` take.
    fn own_rows(&self, region: &Region) -> usize {
        let lines = &region.lines;
        if self.beside {
            return lines.one.len().max(lines.other.len());
        }
        shown(region.kind).iter().map(|side| named(region.kind) + lines.of(*side).len()).sum()
    }

    /// Whether the sides stand beside each other.
    pub(super) fn beside(&self) -> bool {
        self.beside
    }

    pub(super) fn len(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// The rows of a region.
    pub(super) fn of_region(&self, region: usize) -> Range<usize> {
        self.starts[region]..self.starts[region + 1]
    }

    /// Row `at` of `draft`, which the rows were made of.
    pub(super) fn row(&self, draft: &MergeDraft, at: usize) -> Row {
        let number = self.starts.partition_point(|start| *start <= at).saturating_sub(1);
        let number = number.min(draft.regions().len() - 1);
        let region = &draft.regions()[number];
        let mut into = at - self.starts[number];
        let before = self.before_rows(number, region);
        if into < before {
            return match into.checked_sub(1) {
                None => Row::Name { region: number, of: Side::Base },
                Some(line) => {
                    Row::Before { region: number, line: region.lines.base.start as usize + line }
                }
            };
        }
        into -= before;
        let line = |side: Side, into: usize| {
            let lines = region.lines.of(side);
            (into < lines.len()).then(|| lines.start as usize + into)
        };
        if self.beside {
            let (one, other) = (line(Side::One, into), line(Side::Other, into));
            return Row::Lines { region: number, one, other };
        }
        let name = named(region.kind);
        for side in shown(region.kind) {
            if into < name {
                return Row::Name { region: number, of: *side };
            }
            if let Some(line) = line(*side, into - name) {
                let is = |of: Side| (*side == of).then_some(line);
                return Row::Lines { region: number, one: is(Side::One), other: is(Side::Other) };
            }
            into -= name + region.lines.of(*side).len();
        }
        Row::Name { region: number, of: Side::One }
    }

    /// The row with line `line` of `side`, if one has it.
    pub(super) fn of_line(&self, draft: &MergeDraft, side: Side, line: usize) -> Option<usize> {
        let regions = draft.regions();
        let number = regions.partition_point(|region| region.lines.of(side).end as usize <= line);
        let region = regions.get(number)?;
        let into = line.checked_sub(region.lines.of(side).start as usize)?;
        let start = self.starts[number] + self.before_rows(number, region);
        if self.beside {
            return Some(start + into);
        }
        let name = named(region.kind);
        let mut above = 0;
        for shown in shown(region.kind) {
            if *shown == side {
                return Some(start + above + name + into);
            }
            above += name + region.lines.of(*shown).len();
        }
        // The same line of the other side stands for it, or none does.
        (region.kind == Kind::Same || region.kind == Kind::Alike).then_some(start + into)
    }
}

/// The sides whose lines show in one lane: one where they have the same, and
/// where one alone changed them that one.
fn shown(kind: Kind) -> &'static [Side] {
    match kind {
        Kind::Same | Kind::Alike | Kind::One => &[Side::One],
        Kind::Other => &[Side::Other],
        Kind::Place(_) => &[Side::One, Side::Other],
    }
}

/// How many rows a side's name takes in one lane.
fn named(kind: Kind) -> usize {
    usize::from(!matches!(kind, Kind::Same | Kind::Alike))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merging::tests::draft_by;
    use crate::merging::{MergeEdit, Rules};

    /// Line 2 is a place: one line of the one side, two of the other. The other
    /// side alone added a line at the end.
    fn draft() -> MergeDraft {
        draft_by("a\nb\nc\nd\n", "a\nB\nc\nd\n", "a\nx\ny\nc\nd\ne\n", Rules::NONE)
    }

    fn all(draft: &MergeDraft, beside: bool) -> Vec<Row> {
        let rows = Rows::new(draft, beside);
        (0..rows.len()).map(|at| rows.row(draft, at)).collect()
    }

    fn lines(region: usize, one: Option<usize>, other: Option<usize>) -> Row {
        Row::Lines { region, one, other }
    }

    #[test]
    fn beside_each_other_a_region_is_as_high_as_its_longer_side() {
        let draft = draft();
        assert_eq!(
            all(&draft, true),
            [
                lines(0, Some(0), Some(0)),
                lines(1, Some(1), Some(1)),
                lines(1, None, Some(2)),
                lines(2, Some(2), Some(3)),
                lines(2, Some(3), Some(4)),
                lines(3, None, Some(5)),
            ]
        );
    }

    #[test]
    fn in_one_lane_the_sides_stand_under_their_names_where_they_differ() {
        let draft = draft();
        assert_eq!(
            all(&draft, false),
            [
                lines(0, Some(0), None),
                Row::Name { region: 1, of: Side::One },
                lines(1, Some(1), None),
                Row::Name { region: 1, of: Side::Other },
                lines(1, None, Some(1)),
                lines(1, None, Some(2)),
                lines(2, Some(2), None),
                lines(2, Some(3), None),
                Row::Name { region: 3, of: Side::Other },
                lines(3, None, Some(5)),
            ]
        );
    }

    #[test]
    fn the_text_from_before_stands_above_the_place_that_the_person_is_at() {
        let mut draft = draft();
        draft.apply(MergeEdit::show_before(true));
        for beside in [true, false] {
            let rows = all(&draft, beside);
            assert_eq!(rows[1], Row::Name { region: 1, of: Side::Base });
            assert_eq!(rows[2], Row::Before { region: 1, line: 1 });
        }
    }

    #[test]
    fn a_line_is_found_in_the_row_that_has_it() {
        let mut draft = draft();
        for shown in [false, true] {
            draft.apply(MergeEdit::show_before(shown));
            for beside in [true, false] {
                let rows = Rows::new(&draft, beside);
                for at in 0..rows.len() {
                    for side in [Side::One, Side::Other] {
                        if let Some(line) = rows.row(&draft, at).line(side) {
                            assert_eq!(rows.of_line(&draft, side, line), Some(at));
                        }
                    }
                    assert!(rows.of_region(rows.row(&draft, at).region()).contains(&at));
                }
            }
        }
        assert_eq!(Rows::new(&draft, true).of_line(&draft, Side::One, 9), None);
    }
}
