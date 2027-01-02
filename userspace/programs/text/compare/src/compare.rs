// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two versions of a text compared by lines.

use std::ops::Range;

use imara_diff::InternedInput;

use crate::histogram::{self, Changed};
use crate::lines::{Lines, is_blank, is_space, without_end};
use crate::slide;

/// Lines that were taken out and lines that were put in at one place. Either
/// range may be empty, and then says where: before the line it starts at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// The lines of the old text, counted from 0.
    pub old: Range<u32>,
    /// The lines of the new text, counted from 0.
    pub new: Range<u32>,
}

/// Which spaces count when two lines are compared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spaces {
    /// All of them.
    #[default]
    Count,
    /// Those at the end of a line do not, as with Git's
    /// `--ignore-space-at-eol`.
    EndIgnored,
    /// How many there are does not, and none at the end of a line, as with
    /// Git's `-b`.
    AmountIgnored,
    /// None does, as with Git's `-w`.
    Ignored,
}

/// What [`compare`] passes over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Which spaces count.
    pub spaces: Spaces,
    /// `\r\n` and `\n` end a line alike, as with Git's `--ignore-cr-at-eol`.
    pub line_ends_ignored: bool,
    /// A change that only takes out or puts in blank lines is none.
    pub blank_lines_ignored: bool,
}

/// The changes that make the new text of the old one, from top to bottom,
/// with an unchanged line between each two. They are those Git shows with
/// `--histogram --indent-heuristic`.
///
/// No text is too odd for it: bytes that are no letters, a last line without
/// an end, millions of lines or one line of many megabytes. The time grows
/// with the length of the texts, and where texts of many thousand lines differ
/// everywhere, the search gives up the best choice for a quick one.
#[must_use]
pub fn compare(old: &[u8], new: &[u8], options: &Options) -> Vec<Change> {
    let (old, new) = (Lines::new(old), Lines::new(new));
    let (old_keys, new_keys) = (Keys::new(&old, *options), Keys::new(&new, *options));
    let mut input = InternedInput::default();
    input.reserve(old.len(), new.len());
    input.update_before(old_keys.iter(&old));
    input.update_after(new_keys.iter(&new));
    let mut changed = histogram::changed(&input.before, &input.after, input.interner.num_tokens());
    slide::slide(&mut changed, &input.before, &input.after, Some((&old, &new)));
    let mut changes = changes(&changed);
    if options.blank_lines_ignored {
        changes.retain(|change| {
            !old.iter(change.old.clone()).chain(new.iter(change.new.clone())).all(is_blank)
        });
    }
    changes
}

/// The changes between ranges of lines of two texts as a merge needs them:
/// every byte counts, and a change goes as far down as it can, as in Git's.
/// They are counted from the start of the ranges.
pub(crate) fn exact_changes<'t>(
    old: impl ExactSizeIterator<Item = &'t [u8]>,
    new: impl ExactSizeIterator<Item = &'t [u8]>,
) -> Vec<Change> {
    let mut input = InternedInput::default();
    input.reserve(old.len() as u32, new.len() as u32);
    input.update_before(old);
    input.update_after(new);
    let mut changed = histogram::changed(&input.before, &input.after, input.interner.num_tokens());
    slide::slide(&mut changed, &input.before, &input.after, None);
    changes(&changed)
}

/// The groups of changed lines between the unchanged ones of both texts.
fn changes(changed: &Changed) -> Vec<Change> {
    let run = |lines: &[bool], from: u32| {
        from + lines[from as usize..].iter().take_while(|changed| **changed).count() as u32
    };
    let mut changes = Vec::new();
    let (mut old, mut new) = (0, 0);
    while (old as usize) < changed.old.len() || (new as usize) < changed.new.len() {
        let (old_end, new_end) = (run(&changed.old, old), run(&changed.new, new));
        if old_end > old || new_end > new {
            changes.push(Change { old: old..old_end, new: new..new_end });
        }
        (old, new) = (old_end + 1, new_end + 1);
    }
    changes
}

/// What each line of a text is compared by.
struct Keys {
    /// The lines without the spaces that do not count, one behind the other,
    /// and where each ends. Nothing where every byte counts.
    written: Option<(Vec<u8>, Vec<usize>)>,
}

impl Keys {
    fn new(lines: &Lines<'_>, options: Options) -> Self {
        if options.spaces == Spaces::Count && !options.line_ends_ignored {
            return Self { written: None };
        }
        let mut text = Vec::new();
        let mut ends = Vec::with_capacity(lines.len() as usize);
        for line in lines.iter(0..lines.len()) {
            write_key(line, options.spaces, &mut text);
            ends.push(text.len());
        }
        Self { written: Some((text, ends)) }
    }

    fn iter<'k>(&'k self, lines: &'k Lines<'_>) -> impl Iterator<Item = &'k [u8]> + 'k {
        (0..lines.len()).map(move |line| match &self.written {
            None => lines.line(line),
            Some((text, ends)) => &text[crate::lines::bytes(ends, &(line..line + 1))],
        })
    }
}

fn write_key(line: &[u8], spaces: Spaces, key: &mut Vec<u8>) {
    let trimmed = match spaces {
        Spaces::Count => without_end(line),
        _ => &line[..line.iter().rposition(|byte| !is_space(*byte)).map_or(0, |last| last + 1)],
    };
    match spaces {
        Spaces::Count | Spaces::EndIgnored => key.extend_from_slice(trimmed),
        Spaces::Ignored => key.extend(trimmed.iter().filter(|byte| !is_space(**byte))),
        Spaces::AmountIgnored => {
            let mut after_space = false;
            for &byte in trimmed {
                if !is_space(byte) {
                    key.push(byte);
                } else if !after_space {
                    key.push(b' ');
                }
                after_space = is_space(byte);
            }
        }
    }
}
