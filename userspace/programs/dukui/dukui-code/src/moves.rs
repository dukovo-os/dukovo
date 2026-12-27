// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where places of a text are after an edit, so that a color stays at its
//! word until the parser has answered. A color that jumps for a moment as
//! somebody types was moved wrongly here.

use std::ops::Range;

use dukui::Edit;
use dukui_code_protocol::Span;

/// One part of an edit.
struct Part {
    /// What it replaced, in the text before the edit.
    old: Range<usize>,
    /// What took its place, in the text after it.
    new: Range<usize>,
    /// Whether it went on with the word before it.
    goes_on: bool,
}

/// How an edit moves what it does not replace.
pub(crate) struct Moves(Vec<Part>);

impl Moves {
    /// The moves of an edit that a document applied: its parts are in order
    /// and apart.
    pub(crate) fn of(edit: &Edit) -> Moves {
        let (mut added, mut taken) = (0, 0);
        let part = |(old, text): &(Range<usize>, String)| {
            let start = old.start + added - taken;
            added += text.len();
            taken += old.len();
            let is_word = text.chars().all(|letter| letter.is_alphanumeric() || letter == '_');
            Part { old: old.clone(), new: start..start + text.len(), goes_on: is_word }
        };
        Moves(edit.ranges().iter().map(part).collect())
    }

    /// Where something is that started at `at`: after what replaced its
    /// start or was put before it.
    fn start(&self, at: usize) -> usize {
        match self.0[..self.0.partition_point(|part| part.old.start <= at)].last() {
            Some(part) => part.new.end + at.saturating_sub(part.old.end),
            None => at,
        }
    }

    /// Where something ends that ended at `at`: before what replaced its
    /// end or was put after it, unless that went on with the word.
    fn end(&self, at: usize) -> usize {
        let before = self.0.partition_point(|part| part.old.start < at);
        if let Some(next) = self.0.get(before)
            && next.old == (at..at)
            && next.goes_on
        {
            return next.new.end;
        }
        match self.0[..before].last() {
            Some(part) if at > part.old.end => part.new.end + at - part.old.end,
            Some(part) => part.new.start,
            None => at,
        }
    }

    /// Where `range` is; none when nothing of it is left.
    fn range(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let moved = self.start(range.start)..self.end(range.end);
        (moved.start < moved.end).then_some(moved)
    }

    /// Moves `spans`, and drops those of which nothing is left.
    pub(crate) fn spans(&self, spans: &mut Vec<Span>) {
        spans.retain_mut(|span| match self.range(&span.range) {
            Some(range) => {
                span.range = range;
                true
            }
            None => false,
        });
    }

    /// Moves `ranges`, and drops those of which nothing is left.
    pub(crate) fn ranges(&self, ranges: &mut Vec<Range<usize>>) {
        ranges.retain_mut(|range| match self.range(range) {
            Some(moved) => {
                *range = moved;
                true
            }
            None => false,
        });
    }

    /// The part of the text that holds all that came of `range`, with what
    /// was put at its ends.
    pub(crate) fn around(&self, range: &Range<usize>) -> Range<usize> {
        let first = self.0.partition_point(|part| part.old.end < range.start);
        let start = match self.0.get(first) {
            Some(part) if part.old.start <= range.start => part.new.start,
            _ => self.start(range.start),
        };
        let last = self.0[..self.0.partition_point(|part| part.old.start <= range.end)].last();
        start..last.map_or(range.end, |part| part.new.end + range.end.saturating_sub(part.old.end))
    }
}

#[cfg(test)]
mod tests {
    use dukui::EditKind;
    use dukui_code_protocol::Token;

    use super::*;

    fn moves(parts: &[(Range<usize>, &str)]) -> Moves {
        let parts = parts.iter().map(|(range, text)| (range.clone(), (*text).to_owned()));
        Moves::of(&Edit::new(parts.collect(), EditKind::Replace, true))
    }

    #[test]
    fn a_word_keeps_its_color_where_it_goes() {
        let moved = |parts: &[(Range<usize>, &str)]| moves(parts).range(&(4..8));
        assert_eq!(moved(&[(0..1, "")]), Some(3..7), "before it");
        assert_eq!(moved(&[(9..9, "x")]), Some(4..8), "after it");
        assert_eq!(moved(&[(4..4, "x")]), Some(5..9), "at its start");
        assert_eq!(moved(&[(6..6, "x y")]), Some(4..11), "within it");
        assert_eq!(moved(&[(8..8, "x")]), Some(4..9), "a letter more");
        assert_eq!(moved(&[(8..8, "\n")]), Some(4..8), "its line ends");
        assert_eq!(moved(&[(7..8, "")]), Some(4..7), "a letter less");
        assert_eq!(moved(&[(2..5, "ab"), (7..9, "")]), Some(4..6), "both its ends");
        assert_eq!(moved(&[(4..8, "x")]), None, "another word");
        assert_eq!(moved(&[(0..20, "")]), None);
    }

    #[test]
    fn spans_and_folds_move_together_with_the_text_between_them() {
        let moves = moves(&[(0..0, "ab"), (3..6, ""), (9..9, "\n")]);
        let span = |range| Span { range, token: Token::Key };
        let mut spans = vec![span(0..2), span(3..5), span(7..9), span(9..12)];
        moves.spans(&mut spans);
        assert_eq!(spans, [span(2..4), span(6..8), span(9..12)]);
        let mut folds = vec![0..12, 1..6, 4..6];
        moves.ranges(&mut folds);
        assert_eq!(folds, [2..12, 3..5]);
    }

    #[test]
    fn what_was_asked_for_grows_with_what_is_put_at_its_ends() {
        let around = |parts: &[(Range<usize>, &str)]| moves(parts).around(&(4..8));
        assert_eq!(around(&[(4..4, "ab"), (8..8, "\n")]), 4..11);
        assert_eq!(around(&[(0..1, ""), (6..7, "")]), 3..6);
        assert_eq!(around(&[(2..5, "x"), (20..30, "")]), 2..6);
        assert_eq!(around(&[(0..20, "x")]), 0..1);
        assert_eq!(around(&[]), 4..8);
    }
}
