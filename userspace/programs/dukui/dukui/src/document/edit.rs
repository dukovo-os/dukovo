// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A change to a [`TextDocument`](super::TextDocument): the ranges it
//! replaces, what kind of edit it was and whether it begins an undo step
//! (section 14.6 of the design).
//!
//! An editor's command carries an [`Edit`] as an internal command's field
//! (section 9.5), which asks only for `Clone`, `Debug` and `PartialEq`; it
//! is not a `CommandArg`, since no client ever sends one.

use std::error::Error;
use std::fmt;
use std::ops::Range;

use dukui_text::edit::ChangeKind;

use crate::Standard;

/// Says what an edit was, which names its undo step ("Undo Typing") and tells
/// the runtime whether it merges with the step before it (sections 9.10
/// and 14.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EditKind {
    /// Characters the person typed.
    Typing,
    /// Backspace, Delete, or a selection typed over with nothing.
    Delete,
    /// Text pasted from the clipboard.
    Paste,
    /// Text cut to the clipboard.
    Cut,
    /// Text dropped from another place.
    Drop,
    /// A Format command of a rich text editor, such as Bold.
    Format(Standard),
    /// Replace or Replace All.
    Replace,
    /// A completion or suggestion taken.
    Completion,
    /// A task item's box checked or cleared.
    Check,
    /// Text an input method composed and committed.
    InputMethod,
    /// Text dictation produced.
    Dictation,
}

impl EditKind {
    /// The kind of a change the editing core made. The core's format
    /// change does not say which command made it, so it is taken as
    /// `format.style`'s; a rich text editor, which knows the command,
    /// names its edits itself.
    pub(crate) fn of_change(kind: ChangeKind) -> EditKind {
        match kind {
            ChangeKind::Typing => EditKind::Typing,
            ChangeKind::Delete => EditKind::Delete,
            ChangeKind::Paste => EditKind::Paste,
            ChangeKind::Cut => EditKind::Cut,
            ChangeKind::Drop => EditKind::Drop,
            ChangeKind::Format => EditKind::Format(Standard::Style),
            ChangeKind::Replace => EditKind::Replace,
            ChangeKind::Completion => EditKind::Completion,
            ChangeKind::Check => EditKind::Check,
            ChangeKind::InputMethod => EditKind::InputMethod,
            ChangeKind::Dictation => EditKind::Dictation,
            // The core's kinds are this crate's to match; one it gains is
            // typing here until it is given a kind of its own.
            _ => EditKind::Typing,
        }
    }
}

/// Replaces one or more ranges of a document, each with its new text, all
/// applied together so that every offset is the document's before the edit.
/// Typing with several cursors and Replace All are one edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    ranges: Vec<(Range<usize>, String)>,
    kind: EditKind,
    starts_new_step: bool,
}

impl Edit {
    /// An edit that replaces each of `ranges`, byte ranges of the document,
    /// with its text. The ranges may come in any order; they may not
    /// overlap, though one may touch the next.
    #[must_use]
    pub fn new(ranges: Vec<(Range<usize>, String)>, kind: EditKind, starts_new_step: bool) -> Edit {
        Edit { ranges, kind, starts_new_step }
    }

    /// An edit of an app's own that replaces `range` with `text`: a
    /// formatter's or a rename's change. It is an undo step of its own.
    #[must_use]
    pub fn replace(range: Range<usize>, text: impl Into<String>) -> Edit {
        Edit::new(vec![(range, text.into())], EditKind::Replace, true)
    }

    /// What the edit was.
    #[must_use]
    pub fn kind(&self) -> EditKind {
        self.kind
    }

    /// Whether the edit begins an undo step rather than joining the run of
    /// the edits before it.
    #[must_use]
    pub fn starts_new_step(&self) -> bool {
        self.starts_new_step
    }

    /// The ranges it replaces and their new text.
    #[must_use]
    pub fn ranges(&self) -> &[(Range<usize>, String)] {
        &self.ranges
    }

    /// The edit's text, in bytes, which a document's history is bounded by.
    pub(super) fn text_len(&self) -> usize {
        self.ranges.iter().map(|(_, text)| text.len()).sum()
    }

    /// The ranges, in order of their start, which an edit applies and a
    /// history keeps them in.
    pub(super) fn sorted(mut self) -> Edit {
        self.ranges.sort_by_key(|(range, _)| (range.start, range.end));
        self
    }
}

/// Says why a document refused an [`Edit`]. The document stays as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError {
    /// A range ends before it starts.
    Reversed(Range<usize>),
    /// A range reaches past the end of the document.
    Outside {
        /// The range.
        range: Range<usize>,
        /// The document's length in bytes.
        len: usize,
    },
    /// A range starts or ends inside a character.
    NotOnBoundary {
        /// The offset that is not on a character boundary.
        offset: usize,
    },
    /// Two ranges share text.
    Overlap {
        /// The range that starts first.
        earlier: Range<usize>,
        /// The range that starts inside it.
        later: Range<usize>,
    },
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Reversed(range) => write!(f, "the range {range:?} ends before it starts"),
            EditError::Outside { range, len } => {
                write!(f, "the range {range:?} reaches past the document's {len} bytes")
            }
            EditError::NotOnBoundary { offset } => {
                write!(f, "offset {offset} is inside a character")
            }
            EditError::Overlap { earlier, later } => {
                write!(f, "the ranges {earlier:?} and {later:?} overlap")
            }
        }
    }
}

impl Error for EditError {}

crate::recording::kept::own_record!(Edit { ranges, kind, starts_new_step });

crate::recording::kept::own_variants!(EditKind {
    Typing, Delete, Paste, Cut, Drop, Replace, Completion, Check, InputMethod, Dictation;
    Format(standard)
});
