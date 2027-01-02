// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A merge that a person works on: what was before, what two sides made of
//! it, and the result as it stands.
//!
//! [`MergeDraft`] is a value that an app keeps in its state, as it keeps a
//! [`TextDocument`]. It is made of a [`Merge`] away from the window, shown by
//! [`merge_editor`](crate::merge_editor), and changed in one way alone: the app
//! applies the [`MergeEdit`]s that the editor or a client sent, and gets for
//! each the one that takes it back.
//!
//! ```
//! use dukui::merging::{Answer, Merge, MergeDraft, MergeEdit, Rules};
//!
//! let merge = Merge::new(b"a\nb\n", b"a\nmoon\n", b"a\ntide\n", &Rules::ALL);
//! let mut draft = MergeDraft::new(merge)?;
//! assert_eq!(draft.open(), 1);
//!
//! let place = draft.here().unwrap().region;
//! let back = draft.apply(MergeEdit::answer(place, Answer::Other)).unwrap();
//! assert_eq!(draft.result().unwrap().to_string(), "a\ntide\n");
//! draft.apply(back);
//! assert_eq!(draft.open(), 1);
//! # Ok::<(), dukui::merging::NotText>(())
//! ```
//!
//! # How it is made
//!
//! The `Merge` holds the three texts, their regions, and the answer or the rule
//! of each place. The result is a document of its own, in which each region
//! has a part ([`Part`]). Once the person typed in a part, the document alone
//! knows its text: the merge keeps the answer that was there before, so that
//! the view can say "both, and you typed". So a letter costs a letter, and an
//! answer the lines of its place, however long the text is.
//!
//! - `edit` says what an edit asks for;
//! - `apply` works out what that does to the document and to which parts
//!   ([`Swap`](edit::Swap)), and has one function that does it, whose inverse
//!   is another swap;
//! - `typing` says which region typed letters belong to;
//! - `places` tells of the places and goes from one to the next;
//! - `origin` finds who the lines and words of the result come from.
//!
//! When the result is not what the answers say, compare it with
//! [`MergeDraft::to_merge`]'s, as `tests/random.rs` does. When typed letters
//! are lost with an answer, they went to another region than the person meant:
//! look at `typing`.

mod apply;
mod edit;
mod kept;
mod origin;
mod places;
#[cfg(test)]
pub(crate) mod tests;
mod typing;

use std::fmt;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

pub use text_compare::{
    Answer, Defined, Finding, Kind, List, Merge, Names, Open, Proof, Ranges, Region, Rule, Rules,
    Side, State, Structure, Structures, TextSoFar, Warning, carry, names_after,
};

pub use self::edit::MergeEdit;
use self::origin::MadeLines;
pub use self::origin::{Origin, ResultLine};
pub use self::places::{MergePlace, Standing};
use crate::document::TextDocument;
use crate::versions::{VersionOptions, Versions};

#[cfg(test)]
thread_local! {
    /// How many bytes of the result this thread worked out, or read to find who
    /// they are from.
    static WORKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A merge as a person works on it: three texts, what each place was answered
/// with, and the result, which can be typed in.
///
/// It is cheap to clone. Making one compares both sides with the text before,
/// so an app does it in [`Cx::spawn_compute`](crate::Cx::spawn_compute) and
/// sends itself the value.
///
/// Two things are in it that are no part of the merge: the place that the
/// person is at and whether its text from before is open. An undo leads back to
/// the place it changed, and a file that is opened next begins at its first
/// place that needs the person.
#[derive(Clone)]
pub struct MergeDraft {
    texts: Arc<Texts>,
    merge: Arc<Merge>,
    result: TextDocument,
    /// What stands for each region in the result, in their order.
    parts: Arc<Vec<Part>>,
    /// The region that the person is at, which has a change of a side.
    at: Option<usize>,
    shows_before: bool,
}

/// The three texts as documents, and what each side changed.
struct Texts {
    base: TextDocument,
    one: TextDocument,
    other: TextDocument,
    /// The text before and the one side, and the text before and the other.
    changed: [Versions; 2],
}

/// Says that a merge is not one of texts, so that nobody can work on it in an
/// editor: some bytes of it are no UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotText {
    /// The text with such bytes; none where an answer has them.
    pub side: Option<Side>,
}

impl fmt::Display for NotText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.side {
            Some(Side::Base) => "the text before",
            Some(Side::One) => "the one side",
            Some(Side::Other) => "the other side",
            None => "an answer",
        };
        write!(f, "{what} of the merge is no UTF-8 text")
    }
}

impl std::error::Error for NotText {}

/// What stands for a region in the result.
#[derive(Clone, Debug)]
struct Part {
    /// Where it ends, in bytes of the result.
    end: usize,
    /// Whether the person typed in it after it was last answered.
    typed: bool,
    /// Whether its last line got its end only because something comes below.
    lent: bool,
    /// Who its lines come from, once a view asked.
    made: Arc<OnceLock<MadeLines>>,
}

impl MergeDraft {
    /// A draft of `merge`, at its first place that needs the person.
    ///
    /// # Errors
    ///
    /// [`NotText`] if one of the texts or an answer is no UTF-8. An editor could
    /// show such bytes only as something else, and would save that. An app
    /// offers to take one side's file as a whole then.
    pub fn new(merge: Merge) -> Result<MergeDraft, NotText> {
        let document = |side| {
            let text = str::from_utf8(merge.text(side));
            text.map(TextDocument::from).map_err(|_| NotText { side: Some(side) })
        };
        let (base, one) = (document(Side::Base)?, document(Side::One)?);
        let other = document(Side::Other)?;
        let so_far = merge.text_so_far();
        let result = str::from_utf8(&so_far.text).map_err(|_| NotText { side: None })?;
        let result = TextDocument::from(result);
        let changed = [&one, &other].map(|side| Versions::new(&base, side, &VersionOptions::new()));
        let mut parts: Vec<Part> = Vec::with_capacity(so_far.regions.len());
        // The last part with text in it, which ends where the next begins.
        let mut above = 0;
        for (region, range) in so_far.regions.iter().enumerate() {
            let end = parts.last().map_or(0, |part: &Part| part.end);
            if range.start > end {
                parts[above].lent = true;
                parts[above..].iter_mut().for_each(|part| part.end = range.start);
            }
            if !range.is_empty() {
                above = region;
            }
            parts.push(Part { end: range.end, typed: false, lent: false, made: Arc::default() });
        }
        let mut draft = MergeDraft {
            texts: Arc::new(Texts { base, one, other, changed }),
            merge: Arc::new(merge),
            result,
            parts: Arc::new(parts),
            at: None,
            shows_before: false,
        };
        let first = draft.next_place(true).or(draft.places().next().map(|place| place.region));
        draft.at = first;
        Ok(draft)
    }

    /// One of the three texts as the document that the editor shows, for the
    /// colors of its code.
    #[must_use]
    pub fn document(&self, side: Side) -> &TextDocument {
        match side {
            Side::Base => &self.texts.base,
            Side::One => &self.texts.one,
            Side::Other => &self.texts.other,
        }
    }

    /// The result as it stands. A place that is open has the lines from
    /// before in it.
    #[must_use]
    pub fn text_so_far(&self) -> &TextDocument {
        &self.result
    }

    /// The result.
    ///
    /// # Errors
    ///
    /// [`Open`] as long as a place is. Places to look over are no error: they
    /// have their text, and [`MergeDraft::to_look_over`] counts them.
    pub fn result(&self) -> Result<&TextDocument, Open> {
        match self.open() {
            0 => Ok(&self.result),
            places => Err(Open { places }),
        }
    }

    /// The merge with everything that was typed as an answer
    /// ([`Answer::Typed`]): to put the draft away, and to [`carry`] what was
    /// answered over to another merge. Its result is the draft's.
    #[must_use]
    pub fn to_merge(&self) -> Merge {
        let mut merge = (*self.merge).clone();
        let mut start = 0;
        for (region, part) in self.parts.iter().enumerate() {
            let was = self.bytes(region);
            let end = self.end_of_last_line(region).max(start);
            let took = was != (start..end) && !(was.is_empty() && start == end);
            // An end that was lent stays where what was below it is gone.
            let keeps_end = part.lent && end == self.result.len();
            if part.typed || took || keeps_end {
                let place = merge.make_place(region);
                let text = self.result.slice(start..end).into_owned();
                merge.answer(place, Answer::Typed(text.into_bytes()));
            }
            start = end;
        }
        merge
    }

    /// Where the last line that begins in a region ends. A merge ends the last
    /// line of each region, so a line that the person joined with the one below
    /// is the upper region's as a whole. The lines of a place that is open stay
    /// where they are: they are only there until it is answered.
    fn end_of_last_line(&self, region: usize) -> usize {
        let Range { start, mut end } = self.bytes(region);
        let ends_line = |end: usize| end == start || self.result.rope().byte(end - 1) == b'\n';
        for below in region + 1..self.parts.len() {
            let bytes = self.bytes(below);
            let is_open = || self.place_at(below).is_some_and(|it| it.standing() == Standing::Open);
            if ends_line(end) || (!bytes.is_empty() && is_open()) {
                break;
            }
            let text = self.result.slice(bytes.clone());
            end = text.find('\n').map_or(bytes.end, |at| bytes.start + at + 1);
        }
        end
    }

    /// The regions of the three texts, which cover them from start to end. A
    /// region keeps its number as long as the draft lives, and edits name
    /// places by it.
    #[must_use]
    pub fn regions(&self) -> &[Region] {
        self.merge.regions()
    }

    /// The bytes that a region takes in the result.
    ///
    /// # Panics
    ///
    /// As all that take a region: if the draft has none with this number.
    #[must_use]
    pub fn bytes(&self, region: usize) -> Range<usize> {
        let start = region.checked_sub(1).map_or(0, |above| self.parts[above].end);
        start..self.parts[region].end
    }

    /// The region that the byte `at` of the result is in, the last one for the
    /// end of the text.
    #[must_use]
    pub fn region_at(&self, at: usize) -> usize {
        let region = self.parts.partition_point(|part| part.end <= at);
        region.min(self.parts.len() - 1)
    }

    /// Whether the person typed in a region after it was last answered.
    #[must_use]
    pub fn is_typed(&self, region: usize) -> bool {
        self.parts[region].typed
    }

    /// Whether the text from before is open at the place that the person is
    /// at.
    #[must_use]
    pub fn shows_before(&self) -> bool {
        self.shows_before
    }

    /// The text before and one side, compared.
    pub(crate) fn changed(&self, side: Side) -> &Versions {
        &self.texts.changed[usize::from(side == Side::Other)]
    }

    /// Whether this is the very value that `other` is, and not one that reads
    /// the same.
    pub(crate) fn is(&self, other: &MergeDraft) -> bool {
        self.is_of(other)
            && Arc::ptr_eq(&self.merge, &other.merge)
            && self.result.revision() == other.result.revision()
            && (self.at, self.shows_before) == (other.at, other.shows_before)
    }

    /// Whether both are drafts of one merge.
    pub(crate) fn is_of(&self, other: &MergeDraft) -> bool {
        Arc::ptr_eq(&self.texts, &other.texts)
    }

    fn part(&self, region: usize) -> &Part {
        &self.parts[region]
    }
}

impl PartialEq for MergeDraft {
    /// Two are equal when they merge the same texts, were answered alike, have
    /// the same result, and the person is at the same place of them.
    fn eq(&self, other: &MergeDraft) -> bool {
        let texts = |draft: &MergeDraft| {
            [Side::Base, Side::One, Side::Other].map(|side| draft.document(side).clone())
        };
        let states = |draft: &MergeDraft| {
            let merge = &draft.merge;
            (0..merge.places()).map(|place| merge.state(place).clone()).collect::<Vec<State>>()
        };
        let typed = |draft: &MergeDraft| -> Vec<bool> {
            draft.parts.iter().map(|part| part.typed).collect()
        };
        self.is(other)
            || ((self.at, self.shows_before) == (other.at, other.shows_before)
                && self.regions() == other.regions()
                && self.result == other.result
                && typed(self) == typed(other)
                && states(self) == states(other)
                && (self.is_of(other) || texts(self) == texts(other)))
    }
}

impl Eq for MergeDraft {}

impl fmt::Debug for MergeDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MergeDraft")
            .field("places", &self.merge.places())
            .field("open", &self.open())
            .field("to_look_over", &self.to_look_over())
            .finish_non_exhaustive()
    }
}
