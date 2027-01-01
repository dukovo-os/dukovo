// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parts of a document a code editor folds away (section 14.9 of the
//! design). [`Folds`] says what can be folded: ranges the app gives, or the
//! lines indented under another. [`Folded`] holds what the person has folded,
//! which is the view's state and not the document's.
//!
//! A fold hides the lines after the one its range starts on, to the one it
//! ends on. It moves with its text through edits outside it, and opens when
//! an edit, a find or the cursor goes in. The layouts give a hidden line no
//! height (`Stacked::hide`). When a line that should show is hidden, look at
//! `EditorWidget::hide_folds`, which tells them.

use std::ops::Range;
use std::sync::Arc;

use dukui_text::edit::{Change, Source, is_break};

use super::marks::{Marks, Moves};
use super::widget::EditorWidget;
use crate::Text;
use crate::document::TextDocument;
use crate::standard::Standard;
use crate::widget::EventCx;

/// How many empty lines a fold marker looks past for an indented one: a
/// line with more of them under it is not what they belong to.
const EMPTY_MOST: usize = 100;

/// How many bytes of a line are read for its indentation, so that a line of
/// megabytes costs what any other does. One with as many spaces before its
/// first letter counts as empty.
const DEEPEST: usize = 1024;

/// What of a document can be folded. A clone shares the ranges.
#[derive(Clone, Debug, PartialEq)]
pub struct Folds(Kind);

#[derive(Clone, Debug)]
enum Kind {
    Indentation,
    Given(Arc<Given>),
}

/// Clones of the same ranges are told to be the same without comparing them.
impl PartialEq for Kind {
    fn eq(&self, other: &Kind) -> bool {
        match (self, other) {
            (Kind::Indentation, Kind::Indentation) => true,
            (Kind::Given(one), Kind::Given(two)) => Arc::ptr_eq(one, two) || one == two,
            _ => false,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Given {
    revision: u64,
    marks: Marks<()>,
}

impl Folds {
    /// Each line with lines indented further under it folds them.
    #[must_use]
    pub fn by_indentation() -> Folds {
        Folds(Kind::Indentation)
    }

    /// `ranges` of `document` as it is now, in any order: the bodies of
    /// functions, the sections of a page. Folding one hides the lines after
    /// the one it starts on, to the one it ends on.
    #[must_use]
    pub fn new(document: &TextDocument, ranges: impl IntoIterator<Item = Range<usize>>) -> Folds {
        let marks = Marks::new(ranges.into_iter().map(|range| (range, ())));
        Folds(Kind::Given(Arc::new(Given { revision: document.revision(), marks })))
    }

    /// The ranges the app gave, and the revision they are of.
    pub(super) fn given(&self) -> Option<(&Marks<()>, u64)> {
        match &self.0 {
            Kind::Indentation => None,
            Kind::Given(given) => Some((&given.marks, given.revision)),
        }
    }

    /// Whether the line `line` of `text` has lines to fold. `given` are the
    /// app's ranges as they are now.
    pub(super) fn can_fold(
        &self,
        given: &Marks<()>,
        text: &TextDocument,
        line: &Range<usize>,
    ) -> bool {
        match self.0 {
            Kind::Given(_) => given_at(given, line).is_some(),
            Kind::Indentation => {
                let mut lines = depths_from(text, text.paragraph_index(line.start));
                let Some(depth) = lines.next().flatten() else { return false };
                let next = lines.take(EMPTY_MOST).flatten().next();
                next.is_some_and(|next| next > depth)
            }
        }
    }

    /// What folding the line `line` of `text` hides: the bytes from the
    /// line's end to the end of the last line hidden.
    fn at(
        &self,
        given: &Marks<()>,
        text: &TextDocument,
        line: &Range<usize>,
    ) -> Option<Range<usize>> {
        match self.0 {
            Kind::Given(_) => {
                Some(line.end..text.paragraph(given_at(given, line)?.min(text.len())).end)
            }
            Kind::Indentation => {
                let header = text.paragraph_index(line.start);
                let mut lines = depths_from(text, header);
                let depth = lines.next()??;
                let mut last = header;
                for (number, under) in (header + 1..).zip(lines) {
                    match under {
                        Some(deeper) if deeper > depth => last = number,
                        Some(_) => break,
                        None => {}
                    }
                }
                let end = text.paragraph(text.paragraph_start(last)?).end;
                (last > header).then_some(line.end..end)
            }
        }
    }

    /// What Fold at the line `line` hides: what is under the line, or else
    /// the nearest part that the line is in.
    fn around(
        &self,
        given: &Marks<()>,
        text: &TextDocument,
        line: &Range<usize>,
    ) -> Option<Range<usize>> {
        if let Some(own) = self.at(given, text, line) {
            return Some(own);
        }
        match self.0 {
            Kind::Given(_) => {
                let around = given.touching(line).into_iter().rev();
                let mut around = around.filter(|mark| mark.range.start < line.start);
                around.find_map(|mark| self.at(given, text, &text.paragraph(mark.range.start)))
            }
            Kind::Indentation => {
                let mut depth = usize::MAX;
                for number in (0..=text.paragraph_index(line.start)).rev() {
                    match depths_from(text, number).next()? {
                        Some(found) if found < depth && depth != usize::MAX => {
                            let header = text.paragraph(text.paragraph_start(number)?);
                            return self.at(given, text, &header);
                        }
                        Some(0) => return None,
                        Some(found) => depth = depth.min(found),
                        None => {}
                    }
                }
                None
            }
        }
    }

    /// What Fold All hides: every part that is in no other.
    fn outermost(&self, given: &Marks<()>, text: &TextDocument) -> Vec<Range<usize>> {
        let mut found: Vec<Range<usize>> = Vec::new();
        match self.0 {
            Kind::Given(_) => {
                for mark in given.all() {
                    if found.last().is_some_and(|last| mark.range.start <= last.end) {
                        continue;
                    }
                    found.extend(self.at(given, text, &text.paragraph(mark.range.start)));
                }
            }
            Kind::Indentation => {
                // The line the next deeper ones are under, and the last of
                // those.
                let mut header: Option<(usize, usize, usize)> = None;
                let mut close = |header: Option<(usize, usize, usize)>| {
                    let Some((start, last, _)) = header.filter(|(start, last, _)| last > start)
                    else {
                        return;
                    };
                    let end_of = |line| text.paragraph(text.paragraph_start(line).unwrap_or(0)).end;
                    found.push(end_of(start)..end_of(last));
                };
                for (number, depth) in depths_from(text, 0).enumerate() {
                    let Some(depth) = depth else { continue };
                    match &mut header {
                        Some((_, last, of)) if depth > *of => *last = number,
                        _ => close(header.replace((number, number, depth))),
                    }
                }
                close(header);
            }
        }
        found
    }
}

/// Where the widest of the ranges `given` that start on `line` and end past
/// it ends.
fn given_at(given: &Marks<()>, line: &Range<usize>) -> Option<usize> {
    let on = given.touching(line).into_iter();
    let ends = on.filter(|mark| mark.range.start >= line.start && mark.range.end > line.end);
    ends.map(|mark| mark.range.end).max()
}

/// How far in each line of `text` from line `n` on starts.
fn depths_from(text: &TextDocument, n: usize) -> impl Iterator<Item = Option<usize>> {
    text.line_bytes_from(n).map(|line| indentation(line.take(DEEPEST)))
}

/// How far in `line` starts, in letters, a tab going to the next fourth;
/// none for a line with nothing on it.
fn indentation(line: impl Iterator<Item = u8>) -> Option<usize> {
    let mut depth = 0;
    for byte in line {
        match byte {
            b' ' => depth += 1,
            b'\t' => depth += 4 - depth % 4,
            _ => return Some(depth),
        }
    }
    None
}

/// A part of the document that is folded.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fold {
    /// The bytes hidden, from the end of the line that shows them folded.
    pub(super) hidden: Range<usize>,
    /// The lines hidden, counted from 0.
    pub(super) lines: Range<usize>,
}

impl Fold {
    fn new(hidden: Range<usize>, text: &TextDocument) -> Fold {
        let lines = text.paragraph_index(hidden.start) + 1..text.paragraph_index(hidden.end) + 1;
        Fold { hidden, lines }
    }

    /// Whether the cursor at `offset` is in what it hides.
    fn holds(&self, offset: usize) -> bool {
        self.hidden.start < offset && offset <= self.hidden.end
    }
}

/// What the reader says of `fold`.
pub(super) fn said(fold: &Fold) -> Text {
    Text::message("dukui-editor-folded").arg("lines", fold.lines.len() as f64)
}

/// What the person has folded, in order; one may be inside another.
#[derive(Clone, Debug, Default)]
pub(super) struct Folded(Vec<Fold>);

impl Folded {
    /// The fold shown at the end of the line `line`.
    pub(super) fn at_line(&self, line: &Range<usize>) -> Option<&Fold> {
        let at = self.0.partition_point(|fold| fold.hidden.start < line.end);
        self.0.get(at).filter(|fold| fold.hidden.start == line.end)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The lines hidden, in order and apart.
    fn lines(&self) -> Vec<Range<usize>> {
        let mut lines: Vec<Range<usize>> = Vec::with_capacity(self.0.len());
        for fold in &self.0 {
            match lines.last_mut() {
                Some(last) if fold.lines.start <= last.end => {
                    last.end = last.end.max(fold.lines.end);
                }
                _ => lines.push(fold.lines.clone()),
            }
        }
        lines
    }

    fn add(&mut self, fold: Fold) {
        let at = self.0.partition_point(|other| other.hidden.start < fold.hidden.start);
        if self.0.get(at).is_none_or(|other| other.hidden.start != fold.hidden.start) {
            self.0.insert(at, fold);
        }
    }

    /// Opens every fold that hides one of `offsets`. Returns whether one
    /// was.
    fn open_at(&mut self, offsets: &[usize]) -> bool {
        let before = self.0.len();
        self.0.retain(|fold| !offsets.iter().any(|offset| fold.holds(*offset)));
        self.0.len() != before
    }

    /// Follows `changes`, after which the text is `text`: a fold whose text
    /// one of them reached into opens.
    pub(super) fn moved(&mut self, changes: &[Change], text: &TextDocument) {
        if self.0.is_empty() {
            return;
        }
        let moves = Moves::new(changes);
        self.0.retain_mut(|fold| {
            let at = changes.partition_point(|change| change.range.end <= fold.hidden.start);
            let touched =
                changes.get(at).is_some_and(|change| change.range.start < fold.hidden.end);
            // A line break put in at the end of the line that shows the fold
            // leaves the fold on another line.
            let before = at.checked_sub(1).map(|before| &changes[before]);
            let parted = before.is_some_and(|change| {
                change.range.end == fold.hidden.start && change.text.contains(is_break)
            });
            if touched || parted {
                return false;
            }
            // What is put in at the end of the last line hidden is hidden.
            fold.hidden = moves.range(&fold.hidden);
            fold.hidden.end = text.paragraph(fold.hidden.end).end;
            true
        });
        let grew = match (changes, self.0.last()) {
            ([_], Some(last)) => {
                text.paragraph_index(last.hidden.end).cast_signed() + 1
                    - last.lines.end.cast_signed()
            }
            _ => 0,
        };
        for fold in &mut self.0 {
            // One change moves every fold after it by as many lines.
            *fold = match changes {
                [change] if fold.hidden.start >= change.range.start => Fold {
                    hidden: fold.hidden.clone(),
                    lines: fold.lines.start.saturating_add_signed(grew)
                        ..fold.lines.end.saturating_add_signed(grew),
                },
                [_] => continue,
                _ => Fold::new(fold.hidden.clone(), text),
            };
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl EditorWidget {
    /// Tells the layouts which lines are folded away.
    pub(super) fn hide_folds(&mut self) {
        self.input.hide(self.folded.lines());
    }

    /// The line of the document that holds `offset`.
    fn line_at(&self, offset: usize) -> Range<usize> {
        self.work.paragraph(offset.min(self.work.len()))
    }

    /// Folds what is under the line `range`, or opens it.
    pub(super) fn toggle_fold(&mut self, cx: &mut EventCx<'_>, range: &Range<usize>) {
        if let Some(fold) = self.folded.at_line(range) {
            let start = fold.hidden.start;
            self.folded.0.retain(|fold| fold.hidden.start != start);
            self.refolded(cx);
            return;
        }
        let Some(folds) = self.kind.code.as_ref().and_then(|code| code.folds.clone()) else {
            return;
        };
        if let Some(hidden) = folds.at(&self.marks.folds, &self.work, range) {
            self.fold(cx, vec![hidden]);
        }
    }

    /// Hides `parts`, and takes the cursor out of them to the line that
    /// shows them folded.
    fn fold(&mut self, cx: &mut EventCx<'_>, parts: Vec<Range<usize>>) {
        for hidden in parts {
            let fold = Fold::new(hidden, &self.work);
            let head = self.input.editing.selections()[0].head;
            if fold.holds(head) {
                self.input.editing.select(
                    vec![dukui_text::edit::Selection::caret(fold.hidden.start)],
                    &self.work,
                );
            }
            self.folded.add(fold);
        }
        self.refolded(cx);
    }

    /// Lays the text out with the folds as they are now.
    fn refolded(&mut self, cx: &mut EventCx<'_>) {
        self.hide_folds();
        self.input.relay_still(&self.work);
        cx.relayout();
        cx.accessibility_changed();
    }

    /// Does the standard command `standard`, one of the four of folds, and
    /// says what came of it.
    pub(super) fn fold_command(&mut self, cx: &mut EventCx<'_>, standard: Standard) {
        let Some(folds) = self.kind.code.as_ref().and_then(|code| code.folds.clone()) else {
            return;
        };
        let line = self.line_at(self.input.editing.selections()[0].head);
        match standard {
            Standard::Fold => {
                let around = folds.around(&self.marks.folds, &self.work, &line);
                match around.filter(|_| self.folded.at_line(&line).is_none()) {
                    Some(hidden) => {
                        cx.announce(said(&Fold::new(hidden.clone(), &self.work)));
                        self.fold(cx, vec![hidden]);
                    }
                    None => cx.announce(Text::message("dukui-editor-nothing-to-fold")),
                }
            }
            Standard::Unfold => {
                if self.folded.at_line(&line).is_some() {
                    self.toggle_fold(cx, &line);
                    cx.announce(Text::message("dukui-editor-unfolded"));
                } else {
                    cx.announce(Text::message("dukui-editor-nothing-to-unfold"));
                }
            }
            Standard::FoldAll => {
                let all = folds.outermost(&self.marks.folds, &self.work);
                cx.announce(
                    Text::message("dukui-editor-folded-all").arg("parts", all.len() as f64),
                );
                self.fold(cx, all);
            }
            _ => {
                self.folded.clear();
                self.refolded(cx);
                cx.announce(Text::message("dukui-editor-unfolded-all"));
            }
        }
    }

    /// Opens the folds that hide the cursor. Returns whether one was.
    pub(super) fn open_at_cursor(&mut self) -> bool {
        if self.folded.is_empty() {
            return false;
        }
        let selections = self.input.editing.selections();
        let ends: Vec<usize> = selections.iter().flat_map(|one| [one.anchor, one.head]).collect();
        let opened = self.folded.open_at(&ends);
        if opened {
            self.hide_folds();
            self.input.relay(&self.work);
        }
        opened
    }

    /// Says that lines are folded under the line the cursor came to.
    pub(super) fn say_fold(&self, cx: &mut EventCx<'_>, before: usize) {
        let line = self.line_at(self.input.editing.selections()[0].head);
        if let Some(fold) = self.folded.at_line(&line)
            && self.line_at(before) != line
        {
            cx.announce(said(fold));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "a\n  b\n    c\n\n  d\ne\nf\n\tg\n\n";

    fn hidden(folds: &Folds, given: &Marks<()>, text: &TextDocument, line: usize) -> Option<usize> {
        let line = text.paragraph(text.paragraph_start(line).expect("it has the line"));
        let hidden = folds.at(given, text, &line)?;
        assert!(folds.can_fold(given, text, &line));
        assert_eq!(hidden.start, line.end);
        Some(Fold::new(hidden, text).lines.end - 1)
    }

    #[test]
    fn the_lines_indented_under_another_fold_without_the_empty_ones_after() {
        let text = TextDocument::from(CODE);
        let folds = Folds::by_indentation();
        let last: Vec<Option<usize>> =
            (0..8).map(|line| hidden(&folds, &Marks::default(), &text, line)).collect();
        assert_eq!(last, [Some(4), Some(2), None, None, None, None, Some(7), None]);
        let all = folds.outermost(&Marks::default(), &text);
        let lines: Vec<Range<usize>> =
            all.into_iter().map(|part| Fold::new(part, &text).lines).collect();
        assert_eq!(lines, [1..5, 7..8]);
    }

    #[test]
    fn fold_finds_the_part_the_line_is_in() {
        let text = TextDocument::from(CODE);
        let folds = Folds::by_indentation();
        let around = |line: usize| {
            let line = text.paragraph(text.paragraph_start(line).expect("it has the line"));
            let part = folds.around(&Marks::default(), &text, &line)?;
            Some(Fold::new(part, &text).lines)
        };
        assert_eq!(around(2), Some(2..3), "under b");
        assert_eq!(around(4), Some(1..5), "under a");
        assert_eq!(around(5), None);
    }

    #[test]
    fn the_ranges_of_the_app_fold_from_the_line_they_start_on() {
        let text = TextDocument::from(CODE);
        // From a to d, and from b to c.
        let folds = Folds::new(&text, [0..16, 4..11]);
        let (given, _) = folds.given().expect("the ranges are given");
        assert_eq!(hidden(&folds, given, &text, 0), Some(4));
        assert_eq!(hidden(&folds, given, &text, 1), Some(2));
        assert_eq!(hidden(&folds, given, &text, 2), None);
        assert_eq!(folds.outermost(given, &text).len(), 1);
    }

    #[test]
    fn a_fold_moves_through_edits_outside_it_and_opens_for_one_in_it() {
        let folds = Folds::by_indentation();
        let change = |range: Range<usize>, put: &str| Change { range, text: put.to_owned() };
        for (changes, lines) in [
            (vec![change(0..0, "x\ny\n")], Some(3..7)),
            (vec![change(1..1, " {")], Some(1..5)),
            (vec![change(17..18, "")], Some(1..5)),
            (vec![change(0..0, "x\n"), change(17..17, "\n\n")], Some(2..6)),
            (vec![change(16..16, "q")], Some(1..5)),
            (vec![change(16..16, "\nq")], Some(1..5)),
            (vec![change(1..1, " {\n")], None),
            (vec![change(5..6, "q")], None),
            (vec![change(1..2, "")], None),
        ] {
            let mut text = TextDocument::from(CODE);
            let line = text.paragraph(0);
            let part = folds.at(&Marks::default(), &text, &line).expect("a folds");
            let mut folded = Folded::default();
            folded.add(Fold::new(part, &text));
            let edit: Vec<_> =
                changes.iter().map(|one| (one.range.clone(), one.text.clone())).collect();
            text.apply(crate::Edit::new(edit, crate::EditKind::Replace, true)).expect("it fits");
            folded.moved(&changes, &text);
            let found = folded.0.first().map(|fold| fold.lines.clone());
            assert_eq!(found, lines, "{changes:?}");
            if let Some(fold) = folded.0.first() {
                assert_eq!(*fold, Fold::new(fold.hidden.clone(), &text), "{changes:?}");
                assert_eq!(text.paragraph(fold.hidden.end).end, fold.hidden.end, "{changes:?}");
            }
        }
    }
}
