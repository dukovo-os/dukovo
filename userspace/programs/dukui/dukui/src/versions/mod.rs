// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two versions of a text: what came, what went, and which lines of it a
//! person ticked.
//!
//! [`Versions`] compares two documents once, away from the window, and is then
//! a value: an app keeps it in its state and shows it with
//! [`diff_editor`](crate::diff_editor). [`VersionLines`] is a set of lines of
//! both versions, for what is ticked. Neither draws anything.
//!
//! ```
//! use dukui::TextDocument;
//! use dukui::versions::{Side, VersionOptions, Versions};
//!
//! let old = TextDocument::from("one\ntwo\nthree\n");
//! let new = TextDocument::from("one\n2\nthree\n");
//! let versions = Versions::new(&old, &new, &VersionOptions::new());
//! assert_eq!((versions.added(), versions.removed()), (1, 1));
//! assert_eq!(versions.line(Side::New, 1), Some("2"));
//! ```
//!
//! Lines end at `\n`, as in every program that compares files, and are counted
//! from 0. Which lines changed is for the crate `text-compare` to say: when a
//! change is at a place where a person would not see it, look there first. When
//! a part is too long or too short, look at `parts`.

mod lines;
#[cfg(test)]
mod tests;
mod ticked;

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

pub use text_compare::Spaces;
use text_compare::{Change, Lines, Moved};

pub(crate) use self::lines::{LineBreak, SideText};
pub use self::ticked::VersionLines;
use crate::document::TextDocument;

/// How many unchanged lines are shown above and below a change.
const AROUND: usize = 3;

/// The pairs of a change of more lines than this, of both versions together,
/// are found with the rest, and not when it comes into view: a frame has no
/// time for them. Those of a smaller one take 3 ms at most.
const PAIRED_IN_VIEW: usize = 1_000;

/// One of two versions of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// The text from before.
    Old,
    /// The text that it became.
    New,
}

crate::recording::kept::own_variants!(Side { Old, New });

impl Side {
    /// The side across from this one.
    pub(crate) fn other(self) -> Side {
        match self {
            Side::Old => Side::New,
            Side::New => Side::Old,
        }
    }
}

/// How two versions are compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionOptions {
    spaces: Spaces,
    around: usize,
}

impl VersionOptions {
    /// Every space counts, and three unchanged lines are shown around a
    /// change.
    #[must_use]
    pub fn new() -> VersionOptions {
        VersionOptions { spaces: Spaces::default(), around: AROUND }
    }

    /// Which spaces count as a change.
    #[must_use]
    pub fn spaces(mut self, spaces: Spaces) -> VersionOptions {
        self.spaces = spaces;
        self
    }

    /// How many unchanged lines are shown above and below a change.
    #[must_use]
    pub fn lines_around(mut self, lines: usize) -> VersionOptions {
        self.around = lines;
        self
    }
}

impl Default for VersionOptions {
    fn default() -> VersionOptions {
        VersionOptions::new()
    }
}

/// Lines that are not the same in both versions. Between two of them there is
/// always a line that is. One of the ranges may be empty, and then says where
/// the other's lines came in or were taken out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionChange {
    /// The lines that went.
    pub old: Range<usize>,
    /// The lines that came.
    pub new: Range<usize>,
}

/// Changes that stand close together, with the unchanged lines around them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionPart {
    /// Its lines in the old version, those around the changes too.
    pub old: Range<usize>,
    /// Its lines in the new version, those around the changes too.
    pub new: Range<usize>,
    /// Which of [`Versions::changes`] are in it.
    pub changes: Range<usize>,
}

/// A block of lines that stands at another place in the other version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MovedLines {
    pub(crate) old: Range<usize>,
    pub(crate) new: Range<usize>,
}

/// Two versions of a text, compared.
///
/// It is cheap to clone. Comparing long texts takes time in proportion to
/// their lines, so an app does it in [`Cx::spawn_compute`](crate::Cx::spawn_compute),
/// with clones of its documents, and sends itself the value.
#[derive(Clone)]
pub struct Versions(Arc<Compared>);

struct Compared {
    old: SideText,
    new: SideText,
    options: VersionOptions,
    changes: Vec<VersionChange>,
    parts: Vec<VersionPart>,
    /// The moved blocks, in the order of the new version.
    moved: Vec<MovedLines>,
    /// The same, by their places in the order of the old version.
    moved_from: Vec<usize>,
    /// The pairs of the changes too large to pair in view, by the change.
    paired: Vec<(usize, Vec<(usize, usize)>)>,
    added: usize,
    removed: usize,
}

impl Versions {
    /// Compares two versions.
    #[must_use]
    pub fn new(old: &TextDocument, new: &TextDocument, options: &VersionOptions) -> Versions {
        let (old, new) = (SideText::of(old), SideText::of(new));
        let compared = text_compare::Options { spaces: options.spaces, ..Default::default() };
        let changes = text_compare::compare(old.bytes(), new.bytes(), &compared);
        let (old_lines, new_lines) = (Lines::new(old.bytes()), Lines::new(new.bytes()));
        let moved: Vec<MovedLines> = text_compare::moved(&changes, &old_lines, &new_lines)
            .into_iter()
            .map(|Moved { old, new, .. }| MovedLines { old: wide(&old), new: wide(&new) })
            .collect();
        let mut moved_from: Vec<usize> = (0..moved.len()).collect();
        moved_from.sort_unstable_by_key(|at| moved[*at].old.start);
        let paired = (changes.iter().enumerate())
            .filter(|(_, change)| {
                // A change with lines on one side alone has none.
                let both = !change.old.is_empty() && !change.new.is_empty();
                both && change.old.len() + change.new.len() > PAIRED_IN_VIEW
            })
            .map(|(at, change)| (at, pairs_of(change, &old_lines, &new_lines)))
            .collect();
        let changes: Vec<VersionChange> = (changes.iter())
            .map(|change| VersionChange { old: wide(&change.old), new: wide(&change.new) })
            .collect();
        Versions(Arc::new(Compared {
            parts: parts(&changes, options.around, (old.lines(), new.lines())),
            added: changes.iter().map(|change| change.new.len()).sum(),
            removed: changes.iter().map(|change| change.old.len()).sum(),
            options: options.clone(),
            old,
            new,
            changes,
            moved,
            moved_from,
            paired,
        }))
    }

    /// How many lines the new version has that the old one has not.
    #[must_use]
    pub fn added(&self) -> usize {
        self.0.added
    }

    /// How many lines the old version has that the new one has not.
    #[must_use]
    pub fn removed(&self) -> usize {
        self.0.removed
    }

    /// The changes, from top to bottom.
    #[must_use]
    pub fn changes(&self) -> &[VersionChange] {
        &self.0.changes
    }

    /// The changes with the lines around them, from top to bottom.
    #[must_use]
    pub fn parts(&self) -> &[VersionPart] {
        &self.0.parts
    }

    /// The changed lines of a part, for a box that ticks all of it.
    #[must_use]
    pub fn changed_lines(&self, part: &VersionPart) -> VersionLines {
        let mut lines = VersionLines::new();
        for change in self.0.changes.get(part.changes.clone()).unwrap_or_default() {
            lines.add(Side::Old, change.old.clone());
            lines.add(Side::New, change.new.clone());
        }
        lines
    }

    /// How many lines a version has. A last line without an end counts.
    #[must_use]
    pub fn line_count(&self, side: Side) -> usize {
        self.text(side).lines()
    }

    /// A line without its end, or `None` past the last.
    #[must_use]
    pub fn line(&self, side: Side, line: usize) -> Option<&str> {
        let text = self.text(side);
        (line < text.lines()).then(|| text.line(line))
    }

    /// The text of a side.
    pub(crate) fn text(&self, side: Side) -> &SideText {
        match side {
            Side::Old => &self.0.old,
            Side::New => &self.0.new,
        }
    }

    /// The lines of change `at` that became one another, as their places in
    /// both versions.
    pub(crate) fn pairs(&self, at: usize) -> Vec<(usize, usize)> {
        if let Ok(found) = self.0.paired.binary_search_by_key(&at, |(change, _)| *change) {
            return self.0.paired[found].1.clone();
        }
        let change = &self.0.changes[at];
        let (old, new) = (&self.0.old, &self.0.new);
        let old_lines = Lines::new(old.bytes_of(change.old.clone()));
        let new_lines = Lines::new(new.bytes_of(change.new.clone()));
        let whole = Change { old: 0..old_lines.len(), new: 0..new_lines.len() };
        pairs_of(&whole, &old_lines, &new_lines)
            .into_iter()
            .map(|(old, new)| (change.old.start + old, change.new.start + new))
            .collect()
    }

    /// The moved block that holds a line, if it was moved.
    pub(crate) fn moved(&self, side: Side, line: usize) -> Option<&MovedLines> {
        let Compared { moved, moved_from, .. } = &*self.0;
        let (at, found) = match side {
            Side::Old => {
                let after = moved_from.partition_point(|at| moved[*at].old.start <= line);
                let at = *moved_from.get(after.checked_sub(1)?)?;
                (at, &moved[at].old)
            }
            Side::New => {
                let after = moved.partition_point(|block| block.new.start <= line);
                let at = after.checked_sub(1)?;
                (at, &moved[at].new)
            }
        };
        found.contains(&line).then(|| &moved[at])
    }

    /// Whether this is the very value that `other` is, and not one that reads
    /// the same.
    pub(crate) fn is(&self, other: &Versions) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PartialEq for Versions {
    /// Two are equal when they compare the same texts the same way.
    fn eq(&self, other: &Versions) -> bool {
        self.is(other)
            || (self.0.options == other.0.options
                && self.0.old == other.0.old
                && self.0.new == other.0.new)
    }
}

impl Eq for Versions {}

impl fmt::Debug for Versions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Versions")
            .field("added", &self.added())
            .field("removed", &self.removed())
            .field("parts", &self.parts().len())
            .finish_non_exhaustive()
    }
}

/// A range of `text-compare`, whose numbers always fit.
fn wide(lines: &Range<u32>) -> Range<usize> {
    lines.start as usize..lines.end as usize
}

fn pairs_of(change: &Change, old: &Lines<'_>, new: &Lines<'_>) -> Vec<(usize, usize)> {
    text_compare::pairs(change, old, new)
        .into_iter()
        .map(|(old, new)| (old as usize, new as usize))
        .collect()
}

/// The changes with `around` lines above and below each. Two whose lines
/// around would touch are one part.
fn parts(
    changes: &[VersionChange],
    around: usize,
    (old_lines, new_lines): (usize, usize),
) -> Vec<VersionPart> {
    let mut parts: Vec<VersionPart> = Vec::new();
    for (at, change) in changes.iter().enumerate() {
        let above = around.min(change.old.start).min(change.new.start);
        let below = around.min(old_lines - change.old.end).min(new_lines - change.new.end);
        let (old, new) = (change.old.start - above, change.new.start - above);
        let (old_end, new_end) = (change.old.end + below, change.new.end + below);
        match parts.last_mut() {
            Some(last) if last.old.end >= old => {
                last.old.end = old_end;
                last.new.end = new_end;
                last.changes.end = at + 1;
            }
            _ => parts.push(VersionPart {
                old: old..old_end,
                new: new..new_end,
                changes: at..at + 1,
            }),
        }
    }
    parts
}
