// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A change to a draft: what the person, a client or an undo asks for.

use super::{Answer, Rule, State};
use crate::document::Edit;

/// A change to a [`MergeDraft`](super::MergeDraft), which
/// [`MergeDraft::apply`](super::MergeDraft::apply) makes. A
/// [`merge_editor`](crate::merge_editor) sends them, an app makes its own for a
/// client's answer or a button beside the editor, and `apply` gives back the
/// one that undoes the last.
///
/// A place is named by its region
/// ([`MergePlace::region`](super::MergePlace::region)), whose number stays the
/// same as long as the draft lives.
#[derive(Clone, Debug, PartialEq)]
pub struct MergeEdit(pub(super) Asks);

/// What an edit asks for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Asks {
    Type(Edit),
    Answer(usize, Answer),
    Accept(usize),
    AcceptAll(Rule),
    Reopen(usize),
    MakePlace(usize),
    GoTo(usize),
    ShowBefore(bool),
    /// Only an undo or a redo asks for this.
    Swap(Box<Swap>),
}

/// A change worked out: what it does to the document, and what becomes of the
/// parts it touches. What was there before is a swap as well, and undoes it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Swap {
    /// The region that the person is taken to, by an undo as well.
    pub(super) about: Option<usize>,
    /// None where the text stays as it is.
    pub(super) text: Option<Edit>,
    /// Each region with what it is to be, in order.
    pub(super) regions: Vec<(usize, Held)>,
}

/// What a region is, but for its text.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Held {
    /// Where its place stands; none where it is no place.
    pub(super) place: Option<State>,
    pub(super) typed: bool,
    pub(super) lent: bool,
    /// How many bytes it takes in the result.
    pub(super) len: usize,
}

impl MergeEdit {
    /// Changes the text of the result, as a text control does. A place that
    /// it changes counts as answered.
    #[must_use]
    pub fn typed(edit: Edit) -> MergeEdit {
        MergeEdit(Asks::Type(edit))
    }

    /// Answers a place, whatever stood there.
    #[must_use]
    pub fn answer(region: usize, answer: Answer) -> MergeEdit {
        MergeEdit(Asks::Answer(region, answer))
    }

    /// Accepts what a rule filled in at a place.
    #[must_use]
    pub fn accept(region: usize) -> MergeEdit {
        MergeEdit(Asks::Accept(region))
    }

    /// Accepts what a rule filled in, wherever it did.
    #[must_use]
    pub fn accept_all(rule: Rule) -> MergeEdit {
        MergeEdit(Asks::AcceptAll(rule))
    }

    /// Takes back what settled a place, a rule too: it needs the person again,
    /// and has the text from before.
    #[must_use]
    pub fn reopen(region: usize) -> MergeEdit {
        MergeEdit(Asks::Reopen(region))
    }

    /// Makes a place of a region that was settled without the person, as one
    /// that only one side changed. What it has is its answer, so nothing
    /// changes until they give another.
    #[must_use]
    pub fn make_place(region: usize) -> MergeEdit {
        MergeEdit(Asks::MakePlace(region))
    }

    /// Goes to a place. It is no change that can be undone.
    #[must_use]
    pub fn go_to(region: usize) -> MergeEdit {
        MergeEdit(Asks::GoTo(region))
    }

    /// Opens the text from before at the place that the person is at, or
    /// closes it. It is no change that can be undone.
    #[must_use]
    pub fn show_before(shown: bool) -> MergeEdit {
        MergeEdit(Asks::ShowBefore(shown))
    }
}
