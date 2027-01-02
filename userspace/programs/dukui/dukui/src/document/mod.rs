// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`TextDocument`], the text of an editor (section 14.6 of the design): a
//! rope that is cheap to clone and to edit anywhere, a revision that every
//! edit moves on, and the edits of the recent revisions, so an editor given
//! a document it did not change can map its cursors through what happened.
//!
//! [`Edit`] is how a document changes. [`TextDocument::decode`] and
//! [`TextDocument::encode`] read and write a file in the encoding and with
//! the line endings it was found with (`file.rs`). When an edit is refused
//! or a document reads wrong, start at [`TextDocument::apply`] and the
//! tests in `tests.rs` and `dukui/tests/document.rs`.
//!
//! A document keeps its text as it is stored in a file, line breaks
//! included, so a file that uses `\r\n` holds `\r\n` in its rope. Lines
//! and paragraphs end at any break Unicode names (`\n`, `\r\n`, `\r`,
//! vertical tab, form feed, NEL, LS and PS), as the text layout breaks
//! them.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ropey::{Rope, RopeSlice};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

mod asked;
#[cfg(test)]
mod asked_tests;
pub(crate) mod breaks;
mod chosen;
mod commands;
mod contract;
mod desk;
mod disk;
#[cfg(test)]
mod disk_tests;
mod doc;
mod drafts;
mod edit;
mod encoding;
mod file;
#[cfg(test)]
mod golden;
mod keeper;
#[cfg(test)]
mod kinds_tests;
#[cfg(test)]
mod loss_tests;
mod messages;
mod open;
mod package;
mod place;
mod raw;
mod recent;
#[cfg(test)]
mod recorded_tests;
mod saving;
mod source;
mod start;
mod streams;
mod system_file;
mod system_says;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_letter;
mod title;
mod versions;
mod window;
#[cfg(test)]
mod window_tests;

pub(crate) use chosen::{Chosen, paper};
pub(crate) use commands::is_of_window;
pub use contract::{Autosave, Document, DocumentError, Loaded};
#[cfg(feature = "testing")]
pub(crate) use desk::Seen;
pub use desk::ToOpen;
pub(crate) use desk::{AnyDesk, Desk, Stopped};
pub use doc::{Doc, DocChange, DocEdit, DocRead, DocState, doc_changes, doc_states};
pub use edit::{Edit, EditError, EditKind};
pub use encoding::{Encoding, LegacyEncoding, LineEnding};
pub use file::{Decoded, Unencodable};
#[cfg(feature = "testing")]
pub(crate) use keeper::{Keep, MadeBy, Version, Versions};
pub use package::{Package, PackageWriter};
pub(crate) use recent::Recent;
pub use recent::{RecentDocument, recent_documents};
pub use start::{StartCommand, StartPage};
pub use streams::{DocumentReader, DocumentWriter};
pub use system_file::SystemFile;
pub(crate) use window::{DocumentWindow, Source};

/// How many edits a document keeps for [`TextDocument::edits_since`].
const KEPT_EDITS: usize = 1_000;

/// How many bytes of edit text a document keeps for
/// [`TextDocument::edits_since`].
const KEPT_BYTES: usize = 1 << 20;

/// The revision the next document or edit takes. Revisions come from one
/// counter for every document, so two documents that diverge from a common
/// clone never share a revision and a revision names one text only.
static NEXT_REVISION: AtomicU64 = AtomicU64::new(0);

fn next_revision() -> u64 {
    NEXT_REVISION.fetch_add(1, Ordering::Relaxed)
}

/// Holds text as a rope: a plain value in a component's state. Cloning
/// shares the rope, so a clone costs no more for a 100 MB file than for an
/// empty one, and an edit rebuilds only the leaves it touches.
///
/// Offsets are bytes of the UTF-8 text and always lie on character
/// boundaries.
pub struct TextDocument {
    rope: Rope,
    revision: u64,
    history: History,
}

/// How many edits one shared piece of a [`History`] holds.
const PIECE: usize = 32;

/// Up to `PIECE` kept edits, each with the revision it made.
type Piece = Vec<(u64, Arc<Edit>)>;

/// The edits of a document's recent revisions, in pieces that its clones
/// share. A clone copies the few pointers to the pieces, and an edit
/// recorded after it copies only the last piece's pointers to edits, so
/// recording costs the same however much the history holds.
#[derive(Clone, Debug)]
struct History {
    /// The revision before the first kept edit.
    base: u64,
    /// The revision each edit made, with the edit, in increasing order,
    /// `PIECE` to a piece.
    pieces: Vec<Arc<Piece>>,
    /// Where the kept edits start in the first piece: the edits before it
    /// are dropped.
    first: usize,
    /// How many edits are kept.
    kept: usize,
    /// The bytes of text in the kept edits.
    bytes: usize,
}

impl History {
    fn new(base: u64) -> History {
        History { base, pieces: Vec::new(), first: 0, kept: 0, bytes: 0 }
    }

    fn record(&mut self, revision: u64, edit: Edit) {
        self.bytes += edit.text_len();
        self.kept += 1;
        let entry = (revision, Arc::new(edit));
        match self.pieces.last_mut() {
            Some(last) if last.len() < PIECE => Arc::make_mut(last).push(entry),
            _ => self.pieces.push(Arc::new(vec![entry])),
        }
        while self.kept > KEPT_EDITS || self.bytes > KEPT_BYTES {
            self.drop_oldest();
        }
    }

    /// Forgets the oldest kept edit.
    fn drop_oldest(&mut self) {
        let Some(oldest) = self.pieces.first() else { return };
        let (revision, edit) = &oldest[self.first];
        self.base = *revision;
        self.bytes -= edit.text_len();
        self.kept -= 1;
        self.first += 1;
        if self.first == oldest.len() {
            self.pieces.remove(0);
            self.first = 0;
        }
    }

    /// The kept edits with the revision each made, oldest first.
    fn entries(&self) -> impl Iterator<Item = &(u64, Arc<Edit>)> {
        let first = self.first;
        self.pieces
            .iter()
            .enumerate()
            .flat_map(move |(at, piece)| piece[if at == 0 { first } else { 0 }..].iter())
    }

    fn since(&self, revision: u64) -> Option<Vec<&Edit>> {
        let skipped = if revision == self.base {
            0
        } else {
            self.entries().position(|(made, _)| *made == revision)? + 1
        };
        Some(self.entries().skip(skipped).map(|(_, edit)| &**edit).collect())
    }
}

impl TextDocument {
    /// An empty document.
    #[must_use]
    pub fn new() -> TextDocument {
        TextDocument::of(Rope::new())
    }

    fn of(rope: Rope) -> TextDocument {
        let revision = next_revision();
        TextDocument { rope, revision, history: History::new(revision) }
    }

    /// The document's length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    /// Whether the document holds no text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The lines of the document without their breaks. A document that
    /// ends in a break ends in an empty line, as an editor shows it.
    pub fn lines(&self) -> impl ExactSizeIterator<Item = Cow<'_, str>> {
        self.rope.lines().map(|line| text_of(without_break(line)))
    }

    /// The text as the rope that holds it, which costs nothing to clone and
    /// can be read on another thread.
    pub(crate) fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The bytes of each line from line `n` on, without its break. They are
    /// read as they are asked for, so the start of a long line costs no
    /// more than that of a short one.
    pub(crate) fn line_bytes_from(
        &self,
        n: usize,
    ) -> impl Iterator<Item = impl Iterator<Item = u8>> {
        let lines = self.rope.lines_at(n.min(self.rope.len_lines()));
        lines.map(|line| without_break(line).bytes())
    }

    /// Line `n`, counted from 0, without its break; `None` past the last.
    #[must_use]
    pub fn line(&self, n: usize) -> Option<Cow<'_, str>> {
        self.rope.get_line(n).map(|line| text_of(without_break(line)))
    }

    /// The text of `range`. It borrows the rope's text when the range lies
    /// in one piece of it, and copies it otherwise.
    ///
    /// # Panics
    ///
    /// If `range` is reversed, reaches past the end of the document or
    /// starts or ends inside a character, as slicing a `str` does.
    #[must_use]
    pub fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        if let Err(error) = self.check(&range) {
            panic!("cannot slice the document: {error}");
        }
        text_of(self.rope.byte_slice(range))
    }

    /// The whole text in the pieces the document keeps it in, each some
    /// thousand bytes: to write a large one somewhere without a copy of it.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.rope.chunks()
    }

    /// The range of the line that holds `offset`, without its break. An
    /// offset at the end of a line's text, or at the end of the document,
    /// belongs to that line.
    ///
    /// # Panics
    ///
    /// If `offset` is past the end of the document.
    #[must_use]
    pub fn paragraph(&self, offset: usize) -> Range<usize> {
        let len = self.len();
        assert!(offset <= len, "the offset {offset} is out of bounds of the {len} bytes");
        // Most lines lie whole in the piece of the rope that holds
        // `offset`, and are found there much sooner than by the rope's index.
        let (chunk, from, ..) = self.rope.chunk_at_byte(offset);
        let bytes = chunk.as_bytes();
        let at = chunk.floor_char_boundary(offset - from);
        let inside = at > 0 && bytes[at - 1..].starts_with(b"\r\n");
        let start = match (1..=at).rev().find(|end| breaks::ending(&bytes[..*end]) > 0) {
            _ if inside => None,
            None => (from == 0).then_some(0),
            Some(start) => Some(from + start),
        };
        let end = match (at..bytes.len()).find(|start| breaks::starting(&bytes[*start..]) > 0) {
            _ if inside => None,
            None => (from + bytes.len() == len).then_some(len),
            Some(end) => Some(from + end),
        };
        if let (Some(start), Some(end)) = (start, end) {
            return start..end;
        }
        let line = self.rope.byte_to_line(offset);
        let start = self.rope.line_to_byte(line);
        let text = self.rope.line(line);
        start..start + text.len_bytes() - break_len(text)
    }

    /// The line that `offset` is on, counted from 0, however long the
    /// document is: for a foot that says where the cursor is.
    ///
    /// # Panics
    ///
    /// If `offset` is past the end of the document.
    #[must_use]
    pub fn line_of(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset)
    }

    /// Where line `n` starts, counted from 0: the document's end for a line
    /// past the last.
    #[must_use]
    pub fn line_start(&self, n: usize) -> usize {
        if n < self.rope.len_lines() { self.rope.line_to_byte(n) } else { self.len() }
    }

    /// Where `pattern` first occurs, as `str::find` gives it. The empty
    /// pattern occurs at 0.
    #[must_use]
    pub fn find(&self, pattern: &str) -> Option<usize> {
        let Some(overlap) = pattern.len().checked_sub(1) else {
            return Some(0);
        };
        // A match can straddle two chunks, so each is searched behind the
        // end of the one before it, as far back as a match could start.
        let mut window = String::new();
        let mut window_start = 0;
        for chunk in self.rope.chunks() {
            window.push_str(chunk);
            if let Some(found) = window.find(pattern) {
                return Some(window_start + found);
            }
            let mut keep_from = window.len().saturating_sub(overlap);
            while !window.is_char_boundary(keep_from) {
                keep_from += 1;
            }
            window.drain(..keep_from);
            window_start += keep_from;
        }
        None
    }

    /// The document's revision. Every [`apply`](TextDocument::apply) moves
    /// it on, to a number later than any the document had. A revision names
    /// one text of one document and its clones, so an editor that showed a
    /// revision shows the same text again when the numbers are equal.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The edits that took the document from `revision` to its own, in
    /// order. An empty list when `revision` is its own, and `None` when the
    /// document does not know `revision`: it is older than the last 1,000
    /// edits or the last megabyte of edit text, whichever is less, or it
    /// belongs to another document.
    #[must_use]
    pub fn edits_since(&self, revision: u64) -> Option<Vec<&Edit>> {
        if revision == self.revision {
            return Some(Vec::new());
        }
        self.history.since(revision)
    }

    /// Applies every range of `edit` in one pass, from the end, so each
    /// offset is the document's before the edit, and gives the edit that
    /// undoes it.
    ///
    /// The inverse has the edit's kind and begins a step of its own, since
    /// an undo is never part of a run of typing.
    ///
    /// # Errors
    ///
    /// If a range is reversed, reaches past the end of the document or has
    /// an end inside a character, or two ranges overlap. The document stays
    /// as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<Edit, EditError> {
        let edit = edit.sorted();
        self.check_edit(&edit)?;
        let replaced: Vec<String> = edit
            .ranges()
            .iter()
            .map(|(range, _)| self.rope.byte_slice(range.clone()).to_string())
            .collect();
        let inverse = inverse_of(&edit, replaced);
        for (range, text) in edit.ranges().iter().rev() {
            let first = self.rope.byte_to_char(range.start);
            let last = self.rope.byte_to_char(range.end);
            self.rope.remove(first..last);
            self.rope.insert(first, text);
        }
        self.revision = next_revision();
        self.history.record(self.revision, edit);
        Ok(inverse)
    }

    /// Whether a character starts at `offset` or the document ends there, as
    /// `str::is_char_boundary` says it: for an offset that somebody else
    /// tells, which [`slice`](TextDocument::slice) would not take. False
    /// past the end.
    #[must_use]
    pub fn is_char_boundary(&self, offset: usize) -> bool {
        self.rope
            .get_chunk_at_byte(offset)
            .is_some_and(|(chunk, start, ..)| chunk.is_char_boundary(offset - start))
    }

    /// Whether `range` is a range of the document's characters.
    fn check(&self, range: &Range<usize>) -> Result<(), EditError> {
        if range.start > range.end {
            return Err(EditError::Reversed(range.clone()));
        }
        if range.end > self.len() {
            return Err(EditError::Outside { range: range.clone(), len: self.len() });
        }
        match [range.start, range.end].into_iter().find(|&offset| !self.is_char_boundary(offset)) {
            Some(offset) => Err(EditError::NotOnBoundary { offset }),
            None => Ok(()),
        }
    }

    /// Whether the ranges of `edit`, which are in order, are ranges of the
    /// document and apart.
    fn check_edit(&self, edit: &Edit) -> Result<(), EditError> {
        for (range, _) in edit.ranges() {
            self.check(range)?;
        }
        for pair in edit.ranges().windows(2) {
            let (earlier, later) = (&pair[0].0, &pair[1].0);
            if later.start < earlier.end {
                return Err(EditError::Overlap { earlier: earlier.clone(), later: later.clone() });
            }
        }
        Ok(())
    }
}

/// The edit that puts `replaced`, the text of each range of `edit`, back
/// where `edit` puts its new text.
fn inverse_of(edit: &Edit, replaced: Vec<String>) -> Edit {
    let mut grown = 0;
    let mut shrunk = 0;
    let ranges = edit
        .ranges()
        .iter()
        .zip(replaced)
        .map(|((range, text), old)| {
            // Ranges are apart, so `shrunk` never passes `range.start`.
            let start = range.start + grown - shrunk;
            grown += text.len();
            shrunk += range.len();
            (start..start + text.len(), old)
        })
        .collect();
    Edit::new(ranges, edit.kind(), true)
}

/// The bytes of the break that ends `line`, none for the last line.
fn break_len(line: RopeSlice<'_>) -> usize {
    let Some(last) = line.len_chars().checked_sub(1) else {
        return 0;
    };
    match line.char(last) {
        '\n' if last > 0 && line.char(last - 1) == '\r' => 2,
        character @ ('\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}') => {
            character.len_utf8()
        }
        _ => 0,
    }
}

fn without_break(line: RopeSlice<'_>) -> RopeSlice<'_> {
    line.byte_slice(..line.len_bytes() - break_len(line))
}

fn text_of(slice: RopeSlice<'_>) -> Cow<'_, str> {
    slice.as_str().map_or_else(|| Cow::Owned(String::from(slice)), Cow::Borrowed)
}

impl Default for TextDocument {
    fn default() -> TextDocument {
        TextDocument::new()
    }
}

/// A clone shares the rope and the pieces of the history, and is the same
/// revision.
impl Clone for TextDocument {
    fn clone(&self) -> TextDocument {
        TextDocument {
            rope: self.rope.clone(),
            revision: self.revision,
            history: self.history.clone(),
        }
    }
}

impl From<&str> for TextDocument {
    fn from(text: &str) -> TextDocument {
        TextDocument::of(Rope::from_str(text))
    }
}

impl From<String> for TextDocument {
    fn from(text: String) -> TextDocument {
        TextDocument::from(text.as_str())
    }
}

/// By identity first, so two clones of one revision are equal without
/// reading the text, then by content, which reads all of it: `==` is for
/// tests.
impl PartialEq for TextDocument {
    fn eq(&self, other: &TextDocument) -> bool {
        self.revision == other.revision || self.rope == other.rope
    }
}

impl Eq for TextDocument {}

/// The document's length, never its text.
impl fmt::Debug for TextDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextDocument").field("len", &self.len()).finish_non_exhaustive()
    }
}

/// The whole text.
impl fmt::Display for TextDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.rope.chunks().try_for_each(|chunk| f.write_str(chunk))
    }
}

impl Serialize for TextDocument {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// A fresh document with no history, as [`From`] makes one.
impl<'de> Deserialize<'de> for TextDocument {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<TextDocument, D::Error> {
        String::deserialize(deserializer).map(TextDocument::from)
    }
}
