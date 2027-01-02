// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How ranges of a document look: a color of the letters, a ground behind
//! them, a line under them in a severity's color, a box around them
//! (section 14.6 of the design). The app makes [`Decorations`] of a document
//! and keeps them; the editor that shows them moves them through the edits
//! made since, so they stand on their text until the app has new ones.

use std::ops::Range;
use std::sync::Arc;

use super::marks::{Marks, flat};
use crate::document::TextDocument;
use crate::style::Token;

/// How much something found in a text matters: the color and the shape of
/// the line under it, the sign beside its line, and the word the screen
/// reader says before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Worth knowing, and nothing is wrong.
    Note,
    /// May be wrong, and works as it is.
    Warning,
    /// Wrong: it will not work.
    Mistake,
}

/// How one range of a document looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoration {
    range: Range<usize>,
    pub(super) look: Look,
}

/// What a decoration changes of its text's look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Look {
    pub(super) color: Option<Token>,
    pub(super) ground: Option<Token>,
    pub(super) wave: Option<Severity>,
    pub(super) boxed: bool,
}

impl Decoration {
    /// The bytes `range` of a document, which look as the rest until told
    /// otherwise.
    #[must_use]
    pub fn new(range: Range<usize>) -> Decoration {
        Decoration { range, look: Look::default() }
    }

    /// Draws the letters in the color of `token`, as code is highlighted.
    #[must_use]
    pub fn color(mut self, token: Token) -> Decoration {
        self.look.color = Some(token);
        self
    }

    /// Draws the color of `token` behind the letters.
    #[must_use]
    pub fn ground(mut self, token: Token) -> Decoration {
        self.look.ground = Some(token);
        self
    }

    /// Draws a wavy line under the letters in the color of `severity`. In
    /// high contrast each severity's line has a shape of its own.
    #[must_use]
    pub fn wave(mut self, severity: Severity) -> Decoration {
        self.look.wave = Some(severity);
        self
    }

    /// Draws a box around the letters.
    #[must_use]
    pub fn boxed(mut self) -> Decoration {
        self.look.boxed = true;
        self
    }
}

/// The decorations of a document as it was at one revision. They are sorted
/// once, when they are made; a clone shares them, so a view hands the ones
/// its component keeps to the editor each time.
#[derive(Clone, Debug)]
pub struct Decorations(Arc<Made>);

#[derive(Debug, PartialEq)]
struct Made {
    revision: u64,
    marks: Marks<Look>,
}

impl Decorations {
    /// `decorations` of `document` as it is now, in any order. Where two
    /// color the same letters, the one that starts later counts.
    #[must_use]
    pub fn new(
        document: &TextDocument,
        decorations: impl IntoIterator<Item = Decoration>,
    ) -> Decorations {
        let marks = decorations.into_iter().map(|decoration| (decoration.range, decoration.look));
        Decorations(Arc::new(Made { revision: document.revision(), marks: Marks::new(marks) }))
    }

    pub(in crate::controls) fn revision(&self) -> u64 {
        self.0.revision
    }

    /// The parts of `range` that have a color of their own, in order and
    /// apart.
    pub(in crate::controls) fn colors_in(
        &self,
        range: &Range<usize>,
    ) -> Vec<(Range<usize>, Token)> {
        colors_in(self.marks(), range)
    }

    pub(super) fn marks(&self) -> &Marks<Look> {
        &self.0.marks
    }
}

/// The parts of `range` that `marks` give a color of their own, in order and
/// apart.
pub(super) fn colors_in(marks: &Marks<Look>, range: &Range<usize>) -> Vec<(Range<usize>, Token)> {
    flat(marks.touching(range).into_iter().filter_map(|mark| {
        let part = mark.range.start.max(range.start)..mark.range.end.min(range.end);
        mark.what.color.filter(|_| !part.is_empty()).map(|color| (part, color))
    }))
}

/// The same decorations of the same revision; clones of one another are told
/// apart from none without comparing them.
impl PartialEq for Decorations {
    fn eq(&self, other: &Decorations) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}
