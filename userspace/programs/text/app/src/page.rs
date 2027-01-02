// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page that a Markdown text makes, for reading (design section 10).
//!
//! It is read from the whole text after each edit, beside the window where
//! the text is long. So it may be of a text that is a little older than the
//! window's: [`Page::is_of`] says so, and what the person does in the page
//! changes only the text that it is of.

use std::ops::Range;
use std::path::{Component as Part, Path, PathBuf};

use dukui::prelude::*;
use dukui::rich::{BlockId, Link, RichText, SourceMap};
use dukui::{Edit, Sender, TextDocument};
use dukui_code::CodeColors;

use crate::window::EditorCommand;

/// What of a Markdown text shows.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sides {
    /// The text alone.
    #[default]
    Text,
    /// The text and its page beside it.
    Both,
    /// The page alone.
    Page,
}

/// The longest text that is read at once, in bytes: the page then follows
/// each key in the frame that shows it.
const AT_ONCE: usize = 32 * 1024;

/// The longest text whose page is read after each key, in bytes. To take up
/// that of a longer one holds the window up for over half a frame, so it waits
/// until the person rests.
const WHILE_TYPED: usize = 1024 * 1024;

/// The longest text that has a page, in bytes: some ten books.
const MOST: usize = 10 * 1024 * 1024;

/// A page as it was read.
pub struct Read {
    of: TextDocument,
    text: RichText,
    lines: SourceMap,
}

impl Read {
    /// Reads `text`, which takes a while where it is long.
    #[must_use]
    pub fn of(text: &TextDocument) -> Read {
        let (page, lines) = RichText::from_markdown_mapped(&text.to_string());
        Read { of: text.clone(), text: page, lines }
    }

    /// The edit of `text`, which the person may have edited since, that ticks
    /// the box of `task` or takes the tick away. None where the box is no
    /// longer there as it was.
    fn tick(&self, task: BlockId, ticked: bool, text: &TextDocument) -> Option<Edit> {
        let edit = self.lines.tick(task, ticked, &self.of)?;
        let since = text.edits_since(self.of.revision())?;
        let (sign, words) = edit.ranges().first()?;
        // With the box around the sign, to see that it was left alone.
        let around = sign.start - 1..sign.end + 1;
        let around = since.into_iter().try_fold(around, moved)?;
        Some(Edit::replace(around.start + 1..around.end - 1, words.as_str()))
    }
}

/// Whether the page of `text` is read at once.
#[must_use]
pub fn is_short(text: &TextDocument) -> bool {
    text.len() <= AT_ONCE
}

/// Whether the page of `text` is read while the person types.
#[must_use]
pub fn is_read_while_typed(text: &TextDocument) -> bool {
    text.len() <= WHILE_TYPED
}

/// Whether `text` is too long for a page.
#[must_use]
pub fn is_too_long(text: &TextDocument) -> bool {
    text.len() > MOST
}

/// The page that a window shows.
pub struct Page {
    read: Read,
    colors: CodeColors,
}

impl Page {
    /// The page that was `read`, in place of `before`. What its code is
    /// colored in wakes `window`.
    #[must_use]
    pub fn new(read: Read, before: Option<&Page>, window: &Sender<EditorCommand>) -> Page {
        let colors = match before {
            Some(before) => before.colors.read_on(&read.text),
            None => {
                let window = window.clone();
                CodeColors::new(&read.text, move || {
                    // A window that is closed has no colors to show.
                    window.send(EditorCommand::Colored);
                })
            }
        };
        Page { read, colors }
    }

    /// Whether it is the page of `text` as it is now.
    #[must_use]
    pub fn is_of(&self, text: &TextDocument) -> bool {
        self.read.of.revision() == text.revision()
    }

    /// What it says.
    #[must_use]
    pub fn text(&self) -> &RichText {
        &self.read.text
    }

    /// The lines that its parts were read from.
    #[must_use]
    pub fn lines(&self) -> &SourceMap {
        &self.read.lines
    }

    /// The colors of its code.
    #[must_use]
    pub fn colors(&self) -> &CodeColors {
        &self.colors
    }

    /// The part that holds the line `line` of the text, counted from 0.
    #[must_use]
    pub fn part_at(&self, line: usize) -> Option<BlockId> {
        self.read.lines.block_at_line(u32::try_from(line).unwrap_or(u32::MAX))
    }

    /// The first line of the part `block`.
    #[must_use]
    pub fn line_of(&self, block: BlockId) -> usize {
        self.read.lines.lines_of(block).start as usize
    }

    /// The edit of `text` that ticks the box of `task`, or takes the tick
    /// away, if the box is still in it.
    #[must_use]
    pub fn tick(&self, task: BlockId, ticked: bool, text: &TextDocument) -> Option<Edit> {
        self.read.tick(task, ticked, text)
    }
}

/// Where the bytes `range` of a text are after `edit`, if it left them as they
/// were.
fn moved(range: Range<usize>, edit: &Edit) -> Option<Range<usize>> {
    let mut start = range.start;
    for (replaced, by) in edit.ranges() {
        if replaced.end <= range.start {
            start = start + by.len() - replaced.len();
        } else if replaced.start < range.end {
            return None;
        }
    }
    Some(start..start + range.len())
}

/// The file that `link` leads to, for a text that is in `folder`.
#[must_use]
pub fn beside(folder: &Path, link: &Link) -> Option<FileRef> {
    link.file().map(|path| FileRef::at(folder.join(path)))
}

/// The file at the end of a link, as the one that may be open already, or none
/// where there is none. Reads the disk.
#[must_use]
pub fn found(link: &FileRef) -> Option<FileRef> {
    let mut place: PathBuf = link.place().components().collect();
    if place.components().any(|part| part == Part::ParentDir) {
        place = place.parent()?.canonicalize().ok()?.join(place.file_name()?);
    }
    if !place.is_file() {
        return None;
    }
    FileRef::at(place).keep().open_blocking().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_ticked_where_it_went_while_the_page_was_read() {
        let mut text = TextDocument::from("- [ ] é\n- [ ] b\n- [ ] c\n");
        let read = Read::of(&text);
        let task = |at| read.text.id(at).unwrap();
        for (old, new) in [("é\n", "éé\n\n"), (" b", ""), ("- [ ]\n", "1. [ ]\n"), ("- [", "> - [")]
        {
            let at = text.to_string().find(old).unwrap();
            text.apply(Edit::replace(at..at + old.len(), new)).unwrap();
        }
        assert_eq!(text.to_string(), "> - [ ] éé\n\n1. [ ]\n- [ ] c\n");
        text.apply(read.tick(task(2), true, &text).unwrap()).unwrap();
        assert_eq!(text.to_string(), "> - [ ] éé\n\n1. [ ]\n- [x] c\n");
        // These were changed themselves, or are of another text.
        for (at, text) in [
            (0, text.clone()),
            (1, text.clone()),
            (2, text),
            (2, read.of.to_string().as_str().into()),
        ] {
            assert!(read.tick(task(at), true, &text).is_none(), "{at} of {text}");
        }
    }
}
