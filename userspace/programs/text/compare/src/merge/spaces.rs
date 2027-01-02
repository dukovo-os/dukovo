// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One side changed only spaces, the other something else: the other's lines
//! in the one's style.

use std::collections::BTreeMap;

use super::join::Joined;
use super::texts::Texts;
use super::{Ranges, Side};
use crate::compare::{Change, exact_changes};
use crate::lines::{Lines, end_of, indent_of, is_blank, without_end};
use crate::pairs::pairs;
use crate::words::{Kind, pieces, respaced};

/// Fills a place in where exactly one side changed only the spaces of its
/// lines, and says whether it changed those at the start of a line. Where both
/// did, neither is more right than the other.
pub(super) fn fill(texts: &Texts, place: &Ranges) -> Option<(Vec<u8>, bool)> {
    let (spaced, changed) =
        match [Side::One, Side::Other].map(|side| only_spaces(texts, place, side)) {
            [true, false] => (Side::One, Side::Other),
            [false, true] => (Side::Other, Side::One),
            _ => return None,
        };
    let style = Style::new(
        Lines::new(texts.of(Side::Base).text(place.base.clone())),
        Lines::new(texts.of(spaced).text(place.of(spaced))),
    );
    let changed = Lines::new(texts.of(changed).text(place.of(changed)));
    let (before, leading) = (&style.before, style.leading_changed());
    let changes = exact_changes(before.iter(0..before.len()), changed.iter(0..changed.len()));
    let mut joined = Joined::new(texts.line_end);
    let (mut old, mut new) = (0, 0);
    let to_end = Change { old: before.len()..before.len(), new: changed.len()..changed.len() };
    for change in changes.into_iter().chain([to_end]) {
        joined.push(style.spaced.text(old..change.old.start));
        let mut pairs = pairs(&change, before, &changed).into_iter().peekable();
        for line in change.new.clone() {
            let was = pairs.next_if(|(_, new)| *new == line).map(|(old, _)| old);
            joined.push(&style.applied(changed.line(line), was)?);
        }
        (old, new) = (change.old.end, change.new.end);
    }
    debug_assert_eq!((old, new), (before.len(), changed.len()));
    Some((joined.finished(texts, place), leading))
}

/// Whether a side has the same lines as before, but for their spaces. Spaces
/// that part a word, or join two, are no mere spaces, and in a line that is no
/// UTF-8 nobody can tell. A side with all its lines as before changed nothing,
/// which is no style to give to the other.
fn only_spaces(texts: &Texts, place: &Ranges, side: Side) -> bool {
    let (base, after) = (texts.of(Side::Base), texts.of(side));
    let lines = place.of(side);
    place.base.len() == lines.len()
        && base.text(place.base.clone()) != after.text(lines.clone())
        && base
            .iter(place.base.clone())
            .zip(after.iter(lines))
            .all(|(before, after)| before == after || have_the_same_words(before, after))
}

fn have_the_same_words(before: &[u8], after: &[u8]) -> bool {
    let (Ok(before), Ok(after)) = (std::str::from_utf8(before), std::str::from_utf8(after)) else {
        return false;
    };
    let words = |text| pieces(text).into_iter().filter(|piece| piece.kind != Kind::Space);
    words(before).map(|word| &before[word.range]).eq(words(after).map(|word| &after[word.range]))
}

/// The lines of a place before and after one side changed their spaces.
struct Style<'a> {
    before: Lines<'a>,
    spaced: Lines<'a>,
    /// What became of each indent, by what it was: that of the first line
    /// that had it.
    indents: BTreeMap<&'a [u8], &'a [u8]>,
    /// What became of each end of a line, in the same way.
    ends: BTreeMap<&'a [u8], &'a [u8]>,
}

impl<'a> Style<'a> {
    fn new(before: Lines<'a>, spaced: Lines<'a>) -> Self {
        let (mut indents, mut ends) = (BTreeMap::new(), BTreeMap::new());
        for (was, is) in (0..before.len()).map(|line| (before.line(line), spaced.line(line))) {
            if !is_blank(was) {
                indents.entry(indent_of(was)).or_insert_with(|| indent_of(is));
            }
            // A last line may have got an end, or lost it, by what comes below
            // it, which says nothing of the others.
            if !end_of(was).is_empty() && !end_of(is).is_empty() {
                ends.entry(end_of(was)).or_insert_with(|| end_of(is));
            }
        }
        Self { before, spaced, indents, ends }
    }

    fn leading_changed(&self) -> bool {
        (0..self.before.len())
            .any(|line| indent_of(self.before.line(line)) != indent_of(self.spaced.line(line)))
    }

    /// A line in the style of the side that changed the spaces. `was` is the
    /// line before that it was made of. Nothing, where its words cannot be
    /// told from those before, so that the spaces between them would be lost.
    fn applied(&self, line: &[u8], was: Option<u32>) -> Option<Vec<u8>> {
        let content = |line| &without_end(line)[indent_of(line).len()..];
        let (indent, end) = (indent_of(line), end_of(line));
        // What became of an indent or an end. One that no line had stays.
        let (own, own_end) = (
            self.indents.get(indent).copied().unwrap_or(indent),
            self.ends.get(end).copied().unwrap_or(end),
        );
        let Some(was) = was else {
            return Some([own, content(line), own_end].concat());
        };
        let (before, spaced) = (self.before.line(was), self.spaced.line(was));
        let own = if indent == indent_of(before) { indent_of(spaced) } else { own };
        let own_end = if end == end_of(before) { end_of(spaced) } else { own_end };
        if content(before) == content(spaced) {
            return Some([own, content(line), own_end].concat());
        }
        let text = |line| std::str::from_utf8(content(line)).ok();
        let respaced = respaced(text(before)?, text(spaced)?, text(line)?)?;
        Some([own, respaced.as_bytes(), own_end].concat())
    }
}
