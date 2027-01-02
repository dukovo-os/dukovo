// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a view of two versions, from top to bottom: which lines stand
//! in each, in one column or in two. Nothing here knows a height or a window,
//! so a test walks it as it is.
//!
//! Rows are kept in stretches of one kind, so a text costs what its changes
//! cost and not what its lines do. A view of two columns shows a change's
//! lines beside each other in their order, and a gap under the side that has
//! fewer.
//!
//! What lies between two parts is a gap of unchanged lines. Of it a person
//! has opened some from the top and some from the bottom; the rest is hidden in
//! one row. That is the heading of the part below, or a fold of its own where
//! parts have no headings and after the last one.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::versions::{Side, Versions};

/// What a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowKind {
    /// The heading of a part, which hides the lines of the gap above it that
    /// are not shown.
    Heading(usize),
    /// Unchanged lines that are not shown and have no heading below them, by
    /// the gap they are in.
    Fold(usize),
    /// A line that is the same in both versions.
    Same,
    /// Lines of a change.
    Changed(usize),
}

/// A row, and the line of each version that stands in it. Those of a heading
/// and a fold are the first ones it hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) kind: RowKind,
    pub(super) old: Option<usize>,
    pub(super) new: Option<usize>,
}

impl Row {
    pub(super) fn line(&self, side: Side) -> Option<usize> {
        match side {
            Side::Old => self.old,
            Side::New => self.new,
        }
    }

    /// Whether lines of text stand in the row.
    pub(super) fn has_text(&self) -> bool {
        matches!(self.kind, RowKind::Same | RowKind::Changed(_))
    }
}

/// How many lines of a gap a person has opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Opened {
    /// From its top, under the part above.
    pub(super) top: usize,
    /// From its bottom, above the part below.
    pub(super) bottom: usize,
}

/// How the rows are made of two versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Form {
    /// Two columns, and not one.
    pub(super) beside: bool,
    /// Nothing is folded.
    pub(super) whole: bool,
    /// Each part has a heading.
    pub(super) headed: bool,
}

/// Rows of one kind, one after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stretch {
    /// The row it begins with.
    first: usize,
    kind: RowKind,
    old: Range<usize>,
    new: Range<usize>,
}

impl Stretch {
    fn lines(&self, side: Side) -> &Range<usize> {
        match side {
            Side::Old => &self.old,
            Side::New => &self.new,
        }
    }
}

/// The rows of a view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Rows {
    stretches: Vec<Stretch>,
    beside: bool,
    count: usize,
}

impl Rows {
    pub(super) fn new(versions: &Versions, form: Form, opened: &BTreeMap<usize, Opened>) -> Rows {
        let mut rows = Rows { stretches: Vec::new(), beside: form.beside, count: 0 };
        for (at, part) in versions.parts().iter().enumerate() {
            rows.gap(versions, form, at, opened.get(&at).copied().unwrap_or_default());
            let (mut old, mut new) = (part.old.start, part.new.start);
            for change in part.changes.clone() {
                let lines = &versions.changes()[change];
                rows.push(RowKind::Same, old..lines.old.start, new..lines.new.start);
                rows.push(RowKind::Changed(change), lines.old.clone(), lines.new.clone());
                (old, new) = (lines.old.end, lines.new.end);
            }
            rows.push(RowKind::Same, old..part.old.end, new..part.new.end);
        }
        let last = versions.parts().len();
        rows.gap(versions, form, last, opened.get(&last).copied().unwrap_or_default());
        rows
    }

    /// The gap above part `at`, or below the last one, and the part's heading.
    fn gap(&mut self, versions: &Versions, form: Form, at: usize, opened: Opened) {
        let (old, new) = gap(versions, at);
        let hidden = if form.whole { 0 } else { hidden(old.len(), opened) };
        let top = if hidden == 0 { old.len() } else { opened.top };
        self.push(RowKind::Same, old.start..old.start + top, new.start..new.start + top);
        let from = (old.start + top, new.start + top);
        let to = (from.0 + hidden, from.1 + hidden);
        let headed = form.headed && at < versions.parts().len();
        if headed || hidden > 0 {
            let kind = if headed { RowKind::Heading(at) } else { RowKind::Fold(at) };
            self.push(kind, from.0..to.0, from.1..to.1);
        }
        self.push(RowKind::Same, to.0..old.end, to.1..new.end);
    }

    fn push(&mut self, kind: RowKind, old: Range<usize>, new: Range<usize>) {
        let count = match kind {
            RowKind::Heading(_) | RowKind::Fold(_) => 1,
            RowKind::Same => old.len(),
            RowKind::Changed(_) if self.beside => old.len().max(new.len()),
            RowKind::Changed(_) => old.len() + new.len(),
        };
        if count > 0 {
            self.stretches.push(Stretch { first: self.count, kind, old, new });
            self.count += count;
        }
    }

    /// How many rows there are.
    pub(super) fn len(&self) -> usize {
        self.count
    }

    /// Row `at`, which there is.
    pub(super) fn row(&self, at: usize) -> Row {
        let stretch = &self.stretches[self.stretch_of(at)];
        self.row_in(stretch, at - stretch.first)
    }

    /// Every row, from top to bottom.
    pub(super) fn iter(&self) -> impl Iterator<Item = Row> + '_ {
        (0..self.stretches.len()).flat_map(move |at| {
            (0..self.rows_of(at).len()).map(move |into| self.row_in(&self.stretches[at], into))
        })
    }

    /// The rows that are no text: the headings and the folds.
    pub(super) fn bars(&self) -> impl Iterator<Item = usize> + '_ {
        let bars = self
            .stretches
            .iter()
            .filter(|stretch| matches!(stretch.kind, RowKind::Heading(_) | RowKind::Fold(_)));
        bars.map(|stretch| stretch.first)
    }

    /// The row of the heading of `part`.
    pub(super) fn heading(&self, part: usize) -> Option<usize> {
        self.of_kind(RowKind::Heading(part))
    }

    /// The row that hides lines of gap `gap`: a fold, or the heading below.
    pub(super) fn of_gap(&self, gap: usize) -> Option<usize> {
        self.heading(gap).or_else(|| self.of_kind(RowKind::Fold(gap)))
    }

    fn of_kind(&self, kind: RowKind) -> Option<usize> {
        self.stretches.iter().find(|stretch| stretch.kind == kind).map(|stretch| stretch.first)
    }

    fn row_in(&self, stretch: &Stretch, into: usize) -> Row {
        let line =
            |lines: &Range<usize>, into: usize| (into < lines.len()).then(|| lines.start + into);
        let (old, new) = match stretch.kind {
            RowKind::Changed(_) if !self.beside => {
                let under = into.checked_sub(stretch.old.len());
                (line(&stretch.old, into), under.and_then(|into| line(&stretch.new, into)))
            }
            _ => (line(&stretch.old, into), line(&stretch.new, into)),
        };
        Row { kind: stretch.kind, old, new }
    }

    /// The row a line stands in, or the fold that hides it.
    pub(super) fn of_line(&self, side: Side, line: usize) -> Option<usize> {
        let at = self.stretches.partition_point(|stretch| stretch.lines(side).end <= line);
        let stretch = self.stretches.get(at)?;
        let into = line - stretch.lines(side).start;
        Some(match stretch.kind {
            RowKind::Fold(_) | RowKind::Heading(_) => stretch.first,
            RowKind::Changed(_) if !self.beside && side == Side::New => {
                stretch.first + stretch.old.len() + into
            }
            _ => stretch.first + into,
        })
    }

    /// The rows of the first change below row `at`, or of the last above it.
    pub(super) fn change_from(&self, at: usize, below: bool) -> Option<Range<usize>> {
        let here = self.stretch_of(at);
        let found = if below {
            (here + 1..self.stretches.len()).find(|at| self.is_change(*at))
        } else {
            (0..here).rev().find(|at| self.is_change(*at))
        };
        found.map(|at| self.rows_of(at))
    }

    /// The rows of the first change, or of the last.
    pub(super) fn change_at_end(&self, last: bool) -> Option<Range<usize>> {
        let mut all = 0..self.stretches.len();
        let found = if last {
            all.rfind(|at| self.is_change(*at))
        } else {
            all.find(|at| self.is_change(*at))
        };
        found.map(|at| self.rows_of(at))
    }

    fn is_change(&self, stretch: usize) -> bool {
        matches!(self.stretches[stretch].kind, RowKind::Changed(_))
    }

    /// How many lines the heading or the fold at row `at` hides, which are as
    /// many in both versions.
    pub(super) fn hidden(&self, at: usize) -> usize {
        let stretch = &self.stretches[self.stretch_of(at)];
        match stretch.kind {
            RowKind::Heading(_) | RowKind::Fold(_) => stretch.old.len(),
            RowKind::Same | RowKind::Changed(_) => 0,
        }
    }

    /// The lines of a side in rows `rows` that changed, in order.
    pub(super) fn changed(
        &self,
        rows: Range<usize>,
        side: Side,
    ) -> impl Iterator<Item = Range<usize>> + '_ {
        let from = self.stretch_of(rows.start);
        let on_the_way = self.stretches.get(from..).unwrap_or_default().iter();
        let on_the_way = on_the_way.take_while(move |stretch| stretch.first < rows.end);
        on_the_way.filter(|stretch| matches!(stretch.kind, RowKind::Changed(_))).map(
            move |stretch| {
                let lines = stretch.lines(side);
                let under = if side == Side::New && !self.beside { stretch.old.len() } else { 0 };
                let first = stretch.first + under;
                let into = |row: usize| lines.start + row.saturating_sub(first).min(lines.len());
                into(rows.start)..into(rows.end)
            },
        )
    }

    fn stretch_of(&self, at: usize) -> usize {
        self.stretches.partition_point(|stretch| stretch.first <= at).saturating_sub(1)
    }

    fn rows_of(&self, stretch: usize) -> Range<usize> {
        let end = self.stretches.get(stretch + 1).map_or(self.count, |next| next.first);
        self.stretches[stretch].first..end
    }
}

/// The unchanged lines above part `at`, or below the last one, in both
/// versions.
pub(super) fn gap(versions: &Versions, at: usize) -> (Range<usize>, Range<usize>) {
    let parts = versions.parts();
    let above = at.checked_sub(1).and_then(|above| parts.get(above));
    let (old, new) = above.map_or((0, 0), |part| (part.old.end, part.new.end));
    let (old_end, new_end) = parts.get(at).map_or_else(
        || (versions.line_count(Side::Old), versions.line_count(Side::New)),
        |part| (part.old.start, part.new.start),
    );
    (old..old_end, new..new_end)
}

/// How many of `lines` stay hidden. One alone is shown: the fold that stands
/// for it would take as much room.
fn hidden(lines: usize, opened: Opened) -> usize {
    match lines.saturating_sub(opened.top).saturating_sub(opened.bottom) {
        1 => 0,
        hidden => hidden,
    }
}
